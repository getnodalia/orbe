// SPDX-License-Identifier: MIT
//! Particles that move while their scene is edited: a copy of the scene whose emitters run on real
//! time. The scene itself, its history and its file never see it.

use std::rc::Rc;
use std::time::Duration;

use orbe_core::{Handle, Variant};
use orbe_math::Mat4;
use orbe_scene::{Node, SceneTree};

/// The properties a running emitter keeps, which are not of the scene.
const CLOCK: [&str; 3] = ["emitter_time", "emit_stop", "emitter_path"];
/// Longest step, in seconds, so a pause of the editor is not a leap.
const LONGEST_STEP: f64 = 0.1;
/// Shortest time between two moments.
const SHORTEST_WAIT: Duration = Duration::from_millis(16);
/// Longest wait before what happens once happens again, in the emitter's seconds.
const REST: f64 = 0.5;

/// The emitters of the open scene, running.
pub struct Live {
    /// Whether time passes for them.
    pub running: bool,
    copy: Option<Rc<SceneTree>>,
    emitters: Vec<Handle<Node>>,
    of: Option<(u64, u64)>,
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
            of: None,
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
    stop.is_some_and(|s| time >= s + life + REST.min(life * 0.9))
}

impl Live {
    /// The scene at this moment, `now` in seconds, or `None` when nothing in it runs. `tree` is the
    /// scene as of `of`: when that changes the emitters go on from where they were.
    pub fn at(&mut self, tree: &SceneTree, of: (u64, u64), now: f64) -> Option<Rc<SceneTree>> {
        if self.of != Some(of) {
            self.of = Some(of);
            self.take(tree);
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
        let fresh = copy
            .property(*self.emitters.first()?, "emitter_time")
            .is_none();
        if (self.running && dt > 0.0) || fresh {
            let copy = Rc::make_mut(copy);
            for h in &self.emitters {
                if rested(copy, *h) {
                    begin(copy, *h);
                }
                let world = placed(copy, *h);
                orbe_particles::advance(copy, *h, dt, &world);
            }
            self.moments += 1;
        }
        Some(Rc::clone(copy))
    }

    fn take(&mut self, tree: &SceneTree) {
        let before = self.copy.take();
        self.emitters = tree.subtree(tree.root());
        self.emitters.retain(|h| is_emitter(tree, *h));
        if self.emitters.is_empty() {
            return;
        }
        let mut copy = tree.clone();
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

    fn time(t: &SceneTree, h: Handle<Node>) -> f64 {
        orbe_particles::clock(t, h).0
    }

    #[test]
    fn emitters_run_and_the_scene_stays_as_it_was() {
        for kind in ["CPUParticles2D", "GPUParticles3D"] {
            let (t, h) = scene(kind);
            let mut live = Live::default();
            live.at(&t, (1, 0), 5.0).unwrap();
            let stamp = live.stamp();
            let now = live.at(&t, (1, 0), 5.05).unwrap();
            assert!((time(&now, h) - 0.05).abs() < 1e-9);
            assert_ne!(live.stamp(), stamp);
            assert!(t.property(h, "emitter_time").is_none());
            // A long absence is one short step.
            drop(now);
            let later = live.at(&t, (1, 0), 60.0).unwrap();
            assert!((time(&later, h) - 0.15).abs() < 1e-9);
        }
    }

    #[test]
    fn nothing_runs_in_a_scene_without_emitters() {
        let (t, _) = scene("Sprite2D");
        let mut live = Live::default();
        assert!(live.at(&t, (1, 0), 0.0).is_none());
        assert!(!live.any());
    }

    #[test]
    fn an_edit_does_not_start_them_again_but_restarting_does() {
        let (mut t, h) = scene("CPUParticles2D");
        let mut live = Live::default();
        live.at(&t, (1, 0), 0.0);
        live.at(&t, (1, 0), 0.1);
        t.set_property(h, "amount", Variant::Int(40)).unwrap();
        let now = live.at(&t, (2, 0), 0.2).unwrap();
        assert!((time(&now, h) - 0.2).abs() < 1e-9);
        assert_eq!(now.property(h, "amount"), Some(&Variant::Int(40)));
        live.restart();
        let now = live.at(&t, (2, 0), 0.2).unwrap();
        assert_eq!(time(&now, h), 0.0);
    }

    #[test]
    fn paused_ones_stay_and_are_not_drawn_again() {
        let (t, h) = scene("CPUParticles2D");
        let mut live = Live::default();
        live.at(&t, (1, 0), 0.0);
        live.at(&t, (1, 0), 0.1);
        live.running = false;
        let stamp = live.stamp();
        let now = live.at(&t, (1, 0), 0.2).unwrap();
        assert!((time(&now, h) - 0.1).abs() < 1e-9);
        assert_eq!(live.stamp(), stamp);
    }

    #[test]
    fn a_slow_view_is_given_time() {
        let (t, h) = scene("CPUParticles2D");
        let mut live = Live::default();
        live.at(&t, (1, 0), 0.0);
        live.took(Duration::from_millis(100));
        live.took(Duration::ZERO);
        assert!((80..=100).contains(&live.wait().as_millis()));
        let now = live.at(&t, (1, 0), 0.02).unwrap();
        assert_eq!(time(&now, h), 0.0);
        drop(now);
        let now = live.at(&t, (1, 0), 0.09).unwrap();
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
            let now = live.at(&t, (1, 0), f64::from(i) * 0.05).unwrap();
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
        live.at(&t, (1, 0), 0.0);
        live.at(&t, (1, 0), 0.1);
        t.set_property(h, "position", Variant::Vec3(orbe_math::Vec3::X))
            .unwrap();
        let now = live.at(&t, (2, 0), 0.2).unwrap();
        let Some(Variant::Array(places)) = now.property(h, "emitter_path") else {
            panic!("no path");
        };
        assert!(places.len() > 1);
    }
}
