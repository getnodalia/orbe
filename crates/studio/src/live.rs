// SPDX-License-Identifier: MIT
//! Particles that move while their scene is edited, and the animations of the model that is picked:
//! a copy of the scene where they run on real time. The scene itself, its history and its file never see it.

use std::rc::Rc;
use std::time::Duration;

use orbe_core::{Handle, Variant};
use orbe_math::Mat4;
use orbe_runtime::{
    ClipLengths, ModelClips, States, MODEL_CLOCK, STATE, STATES, SWING, SWING_CLOCK,
};
use orbe_scene::{Node, SceneTree};

/// The properties a running emitter keeps, which are not of the scene.
const CLOCK: [&str; 3] = ["emitter_time", "emit_stop", "emitter_path"];
/// The moments of a model a person can set.
const MOMENTS: [&str; 2] = ["model_time", "model_over_time"];
/// Longest step, in seconds, so a pause of the editor is not a leap.
const LONGEST_STEP: f64 = 0.1;
/// Shortest time between two moments.
const SHORTEST_WAIT: Duration = Duration::from_millis(16);
/// Longest wait before what happens once happens again, in the emitter's seconds.
const REST: f64 = 0.5;

/// The node whose animations are shown, the state it is in and what values it is taken to have.
pub type Shown<'a> = (Option<Handle<Node>>, Option<&'a str>, &'a [(String, f64)]);

/// The emitters of the open scene and the picked model, running.
pub struct Live {
    /// Whether time passes for them.
    pub running: bool,
    copy: Option<Rc<SceneTree>>,
    emitters: Vec<Handle<Node>>,
    model: Option<Handle<Node>>,
    /// The moments the scene itself gives the picked model.
    moments_set: [Option<Variant>; 2],
    of: Option<(u64, u64, Option<Handle<Node>>, bool)>,
    /// Seconds that have passed for the paints that go on by themselves.
    time: f64,
    /// The state the picked model is shown in, the one it starts in when none.
    state: Option<String>,
    last: Option<f64>,
    moments: u64,
    /// How long a picture takes to draw.
    cost: Duration,
}

impl Default for Live {
    fn default() -> Self {
        Live {
            running: true,
            copy: None,
            emitters: Vec::new(),
            model: None,
            moments_set: [None, None],
            of: None,
            time: 0.0,
            state: None,
            last: None,
            moments: 0,
            cost: Duration::ZERO,
        }
    }
}

fn is_emitter(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.node(h)
        .is_some_and(|n| orbe_particles::is_2d(n.kind()) || orbe_particles::is_3d(n.kind()))
}

/// The nodes that let bones of the model `h` swing.
fn springs(tree: &SceneTree, h: Handle<Node>) -> impl Iterator<Item = Handle<Node>> + '_ {
    let children = tree.node(h).map_or(&[][..], Node::children).iter();
    let swings = |c: &Handle<Node>| tree.node(*c).is_some_and(|n| n.kind() == SWING);
    children.copied().filter(swings)
}

/// Whether `h` is a model with an animation or hair to show.
fn moves(tree: &SceneTree, h: Handle<Node>) -> bool {
    let named = |key: &str| matches!(tree.property(h, key), Some(Variant::Str(s)) if !s.is_empty());
    tree.node(h).is_some_and(|n| n.kind() == "MeshInstance3D")
        && (named("model_animation")
            || named("model_over")
            || States::of(tree, h).is_some()
            || springs(tree, h).next().is_some())
}

/// The model whose bones the node `h` moves, or the node itself.
fn moved_by(tree: &SceneTree, h: Handle<Node>) -> Handle<Node> {
    let mut at = h;
    while let Some(node) = tree
        .node(at)
        .filter(|n| crate::reach::section(n.kind()).is_some())
    {
        let Some(up) = node.parent() else { break };
        at = up;
    }
    at
}

fn placed(tree: &SceneTree, h: Handle<Node>) -> Mat4 {
    if tree
        .node(h)
        .is_some_and(|n| orbe_particles::is_2d(n.kind()))
    {
        Mat4::from_flat(orbe_collision::world_transform(tree, h))
    } else {
        orbe_collision::space::world_transform(tree, h)
    }
}

fn begin(tree: &mut SceneTree, h: Handle<Node>) {
    for key in CLOCK {
        tree.remove_property(h, key);
    }
    // One that a script turns on is seen too.
    let _ = tree.set_property(h, "emitting", Variant::Bool(true));
}

/// Whether the emitter `h`, which stopped, has had its rest.
fn rested(tree: &SceneTree, h: Handle<Node>) -> bool {
    let (time, stop) = orbe_particles::clock(tree, h);
    let life = match tree.property(h, "lifetime") {
        Some(Variant::Float(f)) => *f,
        Some(Variant::Int(i)) => *i as f64,
        _ => 1.0,
    };
    let life = life.max(orbe_particles::MIN_LIFETIME);
    stop.is_some_and(|s| {
        time >= s + life + orbe_particles::afterlife(tree, h) + REST.min(life * 0.9)
    })
}

impl Live {
    /// The scene at this moment, `now` in seconds, or `None` when nothing in it runs. `tree` is the
    /// scene as of `of`: when that changes the emitters go on from where they were.
    /// `picked` is the node whose animations play, in that state when it has any, as if the values
    /// `lean` names were what it says, with the lengths `clips` gives.
    /// `flows` says that something in it wears a paint that goes on by itself.
    pub fn at(
        &mut self,
        tree: &SceneTree,
        of: (u64, u64),
        (picked, state, lean): Shown<'_>,
        flows: bool,
        clips: &dyn Fn() -> ClipLengths,
        now: f64,
    ) -> Option<Rc<SceneTree>> {
        let picked = picked
            .map(|h| moved_by(tree, h))
            .filter(|h| moves(tree, *h));
        let of = (of.0, of.1, picked, flows);
        if self.of != Some(of) || self.state.as_deref() != state {
            self.of = Some(of);
            self.state = state.map(ToString::to_string);
            self.take(tree, picked, flows);
        }
        let half = self.wait().as_secs_f64() / 2.0;
        let copy = self.copy.as_mut()?;
        let since = self.last.map_or(0.0, |last| now - last);
        // The editor draws itself for other reasons too, such as the pointer moving.
        if self.last.is_none() || since >= half || since < 0.0 {
            self.last = Some(now);
        } else {
            return Some(Rc::clone(copy));
        }
        let dt = since.clamp(0.0, LONGEST_STEP);
        let fresh = self
            .emitters
            .first()
            .is_some_and(|h| copy.property(*h, "emitter_time").is_none());
        if (self.running && dt > 0.0) || fresh {
            self.time += dt;
            let copy = Rc::make_mut(copy);
            for h in &self.emitters {
                if rested(copy, *h) {
                    begin(copy, *h);
                }
                let world = placed(copy, *h);
                orbe_particles::advance(copy, *h, dt, &world);
            }
            if let Some(h) = self.model {
                for (value, now) in lean {
                    let _ = copy.set_property(h, value, Variant::Float(*now));
                }
                // While editing, what an animation carries along walks on the spot.
                let clips = ModelClips::from(clips());
                let (ended, over) = orbe_runtime::advance_model(copy, h, dt, &clips);
                // What plays once plays again.
                if ended {
                    let _ = copy.set_property(h, "model_playing", Variant::Bool(true));
                    let _ = copy.set_property(h, "model_time", Variant::Float(0.0));
                }
                if let Some(name) = tree.property(h, "model_over").filter(|_| over) {
                    let _ = copy.set_property(h, "model_over", name.clone());
                }
            }
            self.moments += 1;
        }
        Some(Rc::clone(copy))
    }

    fn take(&mut self, tree: &SceneTree, picked: Option<Handle<Node>>, flows: bool) {
        let before = self.copy.take();
        self.emitters = tree.subtree(tree.root());
        self.emitters.retain(|h| is_emitter(tree, *h));
        self.model = picked;
        if self.emitters.is_empty() && picked.is_none() && !flows {
            return;
        }
        let mut copy = tree.clone();
        if let Some(h) = picked {
            let _ = copy.set_property(h, "model_playing", Variant::Bool(true));
            // The one that is picked is looked at for as long as it is.
            if let Some(mut states) = States::of(tree, h) {
                states.changes.clear();
                let _ = copy.set_property(h, STATES, states.write());
                let shown = self.state.clone().unwrap_or_default();
                let _ = copy.set_property(h, STATE, Variant::Str(shown));
            }
            let there = before
                .as_ref()
                .and_then(|b| Some((b, b.find(b.root(), &tree.path_of(h)?)?)))
                .filter(|(b, there)| b.property(*there, "model_shown_time").is_some());
            // One that has just been set is shown instead of where the model was.
            let set = MOMENTS.map(|key| tree.property(h, key).cloned());
            let said = set != self.moments_set;
            self.moments_set = set;
            for key in MODEL_CLOCK {
                if said && (MOMENTS.contains(&key) || key == "model_shown_time") {
                    continue;
                }
                if let Some(v) = there.and_then(|(b, there)| b.property(there, key)) {
                    let _ = copy.set_property(h, key, v.clone());
                }
            }
        }
        // Hair goes on from how it was.
        for h in picked.map_or_else(Vec::new, |h| springs(tree, h).collect()) {
            let time = before.as_ref().and_then(|b| {
                let there = b.find(b.root(), &tree.path_of(h)?)?;
                b.property(there, SWING_CLOCK).cloned()
            });
            if let Some(time) = time {
                let _ = copy.set_property(h, SWING_CLOCK, time);
            }
        }
        for h in &self.emitters {
            begin(&mut copy, *h);
            let same = before.as_ref().and_then(|b| {
                let there = b.find(b.root(), &tree.path_of(*h)?)?;
                is_emitter(b, there).then_some((b, there))
            });
            let Some((b, there)) = same else { continue };
            for key in CLOCK {
                if let Some(v) = b.property(there, key) {
                    let _ = copy.set_property(*h, key, v.clone());
                }
            }
            if orbe_particles::clock(b, there).1.is_some() {
                let _ = copy.set_property(*h, "emitting", Variant::Bool(false));
            }
        }
        self.moments += 1;
        self.copy = Some(Rc::new(copy));
    }

    /// Starts every emitter from the beginning.
    pub fn restart(&mut self) {
        self.copy = None;
        self.of = None;
        self.time = 0.0;
    }

    /// Seconds that have passed for the paints that go on by themselves.
    pub fn time(&self) -> f64 {
        self.time
    }

    /// Whether the scene last asked for has emitters.
    #[cfg(test)]
    pub fn any(&self) -> bool {
        self.copy.is_some()
    }

    /// Takes note of how long the view took. One it did not have to draw again took none, so a
    /// long time is forgotten little by little.
    pub fn took(&mut self, time: Duration) {
        self.cost = time.max(self.cost.mul_f32(0.9));
    }

    /// How long to wait for the next moment: as long as the last one took, where pictures are slow,
    /// so the rest of the editor gets as much time as they do.
    pub fn wait(&self) -> Duration {
        self.cost.clamp(SHORTEST_WAIT, Duration::from_millis(500))
    }

    /// A number that differs from one moment to the next.
    pub fn stamp(&self) -> u64 {
        self.moments.wrapping_mul(0x9E37_79B9_7F4A_7C15)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(kind: &str) -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("Root", "Node").unwrap();
        let h = t.add_child(t.root(), "Sparks", kind).unwrap();
        (t, h)
    }

    fn at(live: &mut Live, t: &SceneTree, of: (u64, u64), now: f64) -> Option<Rc<SceneTree>> {
        live.at(t, of, (None, None, &[]), false, &ClipLengths::new, now)
    }

    #[test]
    fn a_model_with_states_stays_in_the_one_that_is_picked() {
        let (mut t, h) = scene("MeshInstance3D");
        let states = "{ \"start\": \"stand\", \"states\": { \"stand\": { \"clip\": \"idle\" }, \
             \"go\": { \"clip\": \"walk\" } }, \"changes\": [ { \"from\": \"stand\", \"to\": \"go\", \
             \"when\": [ { \"value\": \"ready\", \"is\": \"off\" } ] } ] }";
        t.set_property(h, STATES, Variant::parse(states).unwrap())
            .unwrap();
        let mut live = Live::default();
        let mut plays = |state: Option<&str>, now: f64| {
            let shown = live
                .at(
                    &t,
                    (1, 0),
                    (Some(h), state, &[]),
                    false,
                    &ClipLengths::new,
                    now,
                )
                .unwrap();
            shown.property(h, "model_animation").cloned()
        };
        assert_eq!(plays(None, 0.0), None);
        for now in [0.1, 0.2, 0.3] {
            assert_eq!(plays(None, now), Some(Variant::Str("idle".into())));
        }
        for now in [0.4, 0.5] {
            assert_eq!(plays(Some("go"), now), Some(Variant::Str("walk".into())));
        }
        assert!(t.property(h, "model_animation").is_none());
    }

    #[test]
    fn the_picked_model_plays_what_ends_plays_again_and_the_scene_stays() {
        let (mut t, h) = scene("MeshInstance3D");
        let mut set = |key: &str, v: Variant| t.set_property(h, key, v).unwrap();
        set("mesh", Variant::Str("hero.glb".into()));
        set("model_animation", Variant::Str("walk".into()));
        set("model_playing", Variant::Bool(false));
        set("model_loop", Variant::Bool(false));
        set("model_over", Variant::Str("wave".into()));
        let clips = || {
            let lengths = [("walk", 0.25), ("wave", 0.15)];
            let lengths = lengths.map(|(name, length)| (name.to_string(), length));
            [("hero.glb".to_string(), lengths.into())].into()
        };
        let mut live = Live::default();
        assert!(live
            .at(&t, (1, 0), (None, None, &[]), false, &clips, 0.0)
            .is_none());
        let mut seen = Vec::new();
        for i in 0..5 {
            let now = f64::from(i) * 0.1;
            let now = live
                .at(&t, (1, 0), (Some(h), None, &[]), false, &clips, now)
                .unwrap();
            let read = |key: &str| match now.property(h, key) {
                Some(Variant::Float(f)) => (f * 100.0).round() as i32,
                _ => 0,
            };
            assert_eq!(now.property(h, "model_over"), t.property(h, "model_over"));
            seen.push((read("model_time"), read("model_over_time")));
        }
        assert_eq!(seen, [(0, 0), (10, 10), (20, 0), (0, 10), (10, 0)]);
        // An edit goes on from there.
        let now = live
            .at(&t, (2, 0), (Some(h), None, &[]), false, &clips, 0.5)
            .unwrap();
        let time = |t: &SceneTree| match t.property(h, "model_time") {
            Some(Variant::Float(f)) => *f,
            _ => 0.0,
        };
        assert!((time(&now) - 0.2).abs() < 1e-9);
        assert_eq!(t.property(h, "model_time"), None);
        // A moment that is set shows, also while paused.
        live.running = false;
        t.set_property(h, "model_time", Variant::Float(0.05))
            .unwrap();
        let now = live
            .at(&t, (3, 0), (Some(h), None, &[]), false, &clips, 0.6)
            .unwrap();
        assert_eq!(time(&now), 0.05);
        assert!(live
            .at(&t, (3, 0), (None, None, &[]), false, &clips, 0.7)
            .is_none());
    }

    fn time(t: &SceneTree, h: Handle<Node>) -> f64 {
        orbe_particles::clock(t, h).0
    }

    #[test]
    fn emitters_run_and_the_scene_stays_as_it_was() {
        for kind in ["CPUParticles2D", "GPUParticles3D"] {
            let (t, h) = scene(kind);
            let mut live = Live::default();
            at(&mut live, &t, (1, 0), 5.0).unwrap();
            let stamp = live.stamp();
            let now = at(&mut live, &t, (1, 0), 5.05).unwrap();
            assert!((time(&now, h) - 0.05).abs() < 1e-9);
            assert_ne!(live.stamp(), stamp);
            assert!(t.property(h, "emitter_time").is_none());
            // A long absence is one short step.
            drop(now);
            let later = at(&mut live, &t, (1, 0), 60.0).unwrap();
            assert!((time(&later, h) - 0.15).abs() < 1e-9);
        }
    }

    #[test]
    fn nothing_runs_in_a_scene_without_emitters() {
        let (t, _) = scene("Sprite2D");
        let mut live = Live::default();
        assert!(at(&mut live, &t, (1, 0), 0.0).is_none());
        assert!(!live.any());
    }

    #[test]
    fn a_paint_that_flows_goes_on_and_can_be_paused() {
        let (t, _) = scene("MeshInstance3D");
        let mut live = Live::default();
        let clips = ClipLengths::new;
        let go = |live: &mut Live, revision, now| {
            let none = (None, None, &[][..]);
            assert!(live
                .at(&t, (revision, 0), none, true, &clips, now)
                .is_some());
            (live.time() * 100.0).round() as i32
        };
        assert_eq!(go(&mut live, 1, 0.0), 0);
        assert_eq!(go(&mut live, 1, 0.05), 5);
        // An edit goes on from there.
        assert_eq!(go(&mut live, 2, 0.1), 10);
        live.running = false;
        assert_eq!(go(&mut live, 2, 0.2), 10);
        live.restart();
        assert_eq!(go(&mut live, 2, 0.3), 0);
    }

    #[test]
    fn an_edit_does_not_start_them_again_but_restarting_does() {
        let (mut t, h) = scene("CPUParticles2D");
        let mut live = Live::default();
        at(&mut live, &t, (1, 0), 0.0);
        at(&mut live, &t, (1, 0), 0.1);
        t.set_property(h, "amount", Variant::Int(40)).unwrap();
        let now = at(&mut live, &t, (2, 0), 0.2).unwrap();
        assert!((time(&now, h) - 0.2).abs() < 1e-9);
        assert_eq!(now.property(h, "amount"), Some(&Variant::Int(40)));
        live.restart();
        let now = at(&mut live, &t, (2, 0), 0.2).unwrap();
        assert_eq!(time(&now, h), 0.0);
    }

    #[test]
    fn paused_ones_stay_and_are_not_drawn_again() {
        let (t, h) = scene("CPUParticles2D");
        let mut live = Live::default();
        at(&mut live, &t, (1, 0), 0.0);
        at(&mut live, &t, (1, 0), 0.1);
        live.running = false;
        let stamp = live.stamp();
        let now = at(&mut live, &t, (1, 0), 0.2).unwrap();
        assert!((time(&now, h) - 0.1).abs() < 1e-9);
        assert_eq!(live.stamp(), stamp);
    }

    #[test]
    fn a_slow_view_is_given_time() {
        let (t, h) = scene("CPUParticles2D");
        let mut live = Live::default();
        at(&mut live, &t, (1, 0), 0.0);
        live.took(Duration::from_millis(100));
        live.took(Duration::ZERO);
        assert!((80..=100).contains(&live.wait().as_millis()));
        let now = at(&mut live, &t, (1, 0), 0.02).unwrap();
        assert_eq!(time(&now, h), 0.0);
        drop(now);
        let now = at(&mut live, &t, (1, 0), 0.09).unwrap();
        assert!((time(&now, h) - 0.09).abs() < 1e-9);
    }

    #[test]
    fn what_happens_once_happens_again_after_a_rest() {
        let (mut t, h) = scene("CPUParticles2D");
        t.set_property(h, "one_shot", Variant::Bool(true)).unwrap();
        t.set_property(h, "emitting", Variant::Bool(false)).unwrap();
        t.set_property(h, "lifetime", Variant::Float(0.5)).unwrap();
        let mut live = Live::default();
        let (mut starts, mut ends, mut last) = (0, 0, f64::INFINITY);
        for i in 0..100 {
            let now = at(&mut live, &t, (1, 0), f64::from(i) * 0.05).unwrap();
            let at = time(&now, h);
            starts += u32::from(at < last);
            ends += u32::from(at > 1.0 && last <= 1.0);
            last = at;
        }
        // Five seconds of half a second, its particles' half and the rest.
        assert!((3..=4).contains(&starts), "{starts}");
        assert!(ends >= 2, "{ends}");
    }

    #[test]
    fn an_emitter_that_moves_leaves_its_particles_behind() {
        let (mut t, h) = scene("CPUParticles3D");
        let mut live = Live::default();
        at(&mut live, &t, (1, 0), 0.0);
        at(&mut live, &t, (1, 0), 0.1);
        t.set_property(h, "position", Variant::Vec3(orbe_math::Vec3::X))
            .unwrap();
        let now = at(&mut live, &t, (2, 0), 0.2).unwrap();
        let Some(Variant::Array(places)) = now.property(h, "emitter_path") else {
            panic!("no path");
        };
        assert!(places.len() > 1);
    }

    #[test]
    fn hair_swings_while_it_or_its_model_is_picked_and_goes_on_after_a_change() {
        let (t, model) = scene("MeshInstance3D");
        let mut t = t;
        let hair = t.add_child(model, "Hair", SWING).unwrap();
        let ball = t.add_child(hair, "Ball", "SpringBoneCollisionSphere3D");
        let mut live = Live::default();
        let mut see = |t: &SceneTree, of, picked, now| {
            let shown = (Some(picked), None, &[][..]);
            let now = live
                .at(t, of, shown, false, &ClipLengths::new, now)
                .unwrap();
            now.property(hair, SWING_CLOCK).cloned()
        };
        assert_eq!(see(&t, (1, 0), ball.unwrap(), 0.0), None);
        let half = Some(Variant::Float(0.05));
        assert_eq!(see(&t, (1, 0), hair, 0.05), half);
        assert_eq!(see(&t, (2, 0), model, 0.05), half);
        assert_eq!(t.property(hair, SWING_CLOCK), None);
    }
}
