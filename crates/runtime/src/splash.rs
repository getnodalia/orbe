// SPDX-License-Identifier: MIT
//! What goes into a `Water3D` and comes out of it: it tells its script and whoever listens
//! (`entered` and `exited`, with the path of the body, as areas do), and throws up drops and rings
//! as large as the blow, unless its `splashes` are off.

use crate::areas::AreaEvent;
use crate::bodies::STEP;
use orbe_core::{Handle, Variant};
use orbe_land::{Splash, Water};
use orbe_math::{Color, Vec3};
use orbe_scene::{Node, SceneTree};
use std::collections::HashMap;

/// Slowest a body may fall for the water to be thrown up, in metres each second.
const GENTLE: f32 = 0.8;
/// How much of its height a body has to be over the water to have left it, so that one that
/// bobs up and down does not come and go.
const CLEAR: f32 = 0.15;
/// Most splashes whose drops are in the air at once.
const MOST: usize = 12;
/// What the nodes of the drops are called, before their number.
const DROPS: &str = "Splash";
/// How long drops last, in seconds.
const LASTS: f32 = 1.6;

/// How a body is beside the waters of the scene.
pub(crate) struct Dip {
    /// The body.
    pub body: Handle<Node>,
    /// Where its place is.
    pub place: Vec3,
    /// How far down from its place it goes, how far up and how wide it is from its middle.
    pub reach: (f32, f32, f32),
    /// The water it is over or in, and how high that is there.
    pub water: Option<(Handle<Node>, f32)>,
}

/// What is known of a body since the last step.
struct Known {
    water: Option<Handle<Node>>,
    place: Vec3,
}

/// The bodies that are in some water and the drops they threw up.
#[derive(Default)]
pub(crate) struct Splashes {
    known: HashMap<Handle<Node>, Known>,
    drops: Vec<(Handle<Node>, f64)>,
}

impl Splashes {
    /// Looks at where every body is, at `time`: what they have gone into and come out of.
    pub(crate) fn look(&mut self, tree: &mut SceneTree, dips: &[Dip], time: f64) -> Vec<AreaEvent> {
        self.drops.retain(|(h, end)| {
            // A clock that went back is that of another game.
            let over = time > *end || time + 60.0 < *end;
            if over {
                let _ = tree.remove(*h);
            }
            !over && tree.node(*h).is_some()
        });
        let mut events = Vec::new();
        let mut known = HashMap::with_capacity(dips.len());
        for dip in dips {
            let before = self.known.remove(&dip.body);
            let was = before.as_ref().and_then(|k| k.water);
            let (down, up, wide) = dip.reach;
            let now = dip.water.and_then(|(water, surface)| {
                let low = dip.place.y - down;
                let spare = if was == Some(water) {
                    (down + up) * CLEAR
                } else {
                    0.0
                };
                (low < surface + spare).then_some(water)
            });
            if was != now {
                let other = tree.path_of(dip.body).unwrap_or_default();
                let mut tell = |area: Option<Handle<Node>>, entered: bool| {
                    if let Some(area) = area.filter(|a| tree.node(*a).is_some()) {
                        let other = other.clone();
                        events.push(AreaEvent {
                            area,
                            other,
                            entered,
                        });
                    }
                };
                tell(was, false);
                tell(now, true);
                // What is in the water from the start has not fallen in it.
                let speed = before.map(|k| (dip.place - k.place) * (1.0 / STEP as f32));
                let wet = now.is_some();
                let surface = dip.water.filter(|(w, _)| now.or(was) == Some(*w));
                if let (Some(speed), Some((water, surface))) = (speed, surface) {
                    let at = Vec3::new(dip.place.x, surface, dip.place.z);
                    let fast = if wet { -speed.y } else { speed.y * 0.5 };
                    self.throw(tree, water, (at, speed), fast, wide, time);
                }
            }
            let place = dip.place;
            known.insert(dip.body, Known { water: now, place });
        }
        self.known = known;
        events
    }

    /// Throws up the water where something `wide` from its middle went through its surface.
    fn throw(
        &mut self,
        tree: &mut SceneTree,
        water: Handle<Node>,
        (at, speed): (Vec3, Vec3),
        fast: f32,
        wide: f32,
        time: f64,
    ) {
        let off = !Water::of(tree, water).splashes;
        if off || !fast.is_finite() || fast < GENTLE || !at.is_finite() {
            return;
        }
        let wide = wide.clamp(0.02, 6.0);
        // No blow is faster than what falls from as high as a house.
        let fast = fast.min(14.0);
        Splash {
            x: at.x,
            z: at.z,
            time: time as f32,
            tall: (0.035 * fast * wide.sqrt()).min(0.45),
        }
        .add(tree, water);
        if self.drops.len() >= MOST {
            let (oldest, _) = self.drops.remove(0);
            let _ = tree.remove(oldest);
        }
        let free = (0..=MOST).find_map(|i| {
            let name = format!("{DROPS}{i}");
            tree.add_child(water, &name, "CPUParticles3D").ok()
        });
        let Some(drops) = free else { return };
        self.drops.push((drops, time + f64::from(LASTS) * 2.0));
        let number = |v: f32| Variant::Float(f64::from(v));
        let up = (fast * 0.7 + 0.8).min(8.0);
        let size = (0.007 + 0.016 * wide.sqrt()).min(0.05);
        let many = (20.0 + 60.0 * fast.sqrt() * wide.sqrt()).min(260.0);
        let lean = Vec3::new(speed.x, 0.0, speed.z) * 0.12;
        for (key, value) in [
            ("top_level", Variant::Bool(true)),
            ("position", Variant::Vec3(at)),
            ("one_shot", Variant::Bool(true)),
            ("explosiveness", number(0.92)),
            ("lifetime", number(LASTS)),
            ("amount", Variant::Int(many as i64)),
            // They leave from around what fell.
            ("emission_shape", Variant::Int(6)),
            ("emission_ring_axis", Variant::Vec3(Vec3::Y)),
            ("emission_ring_height", number(0.05)),
            ("emission_ring_inner_radius", number(wide * 0.5)),
            ("emission_ring_radius", number(wide * 1.05)),
            ("direction", Variant::Vec3(Vec3::Y + lean)),
            ("spread", number(28.0)),
            ("initial_velocity_min", number(up * 0.3)),
            ("initial_velocity_max", number(up)),
            ("radial_accel_min", number(0.4)),
            ("radial_accel_max", number(1.6)),
            ("gravity", Variant::Vec3(Vec3::new(0.0, -9.8, 0.0))),
            // Drawn out along their way, as they are seen.
            ("particle_flag_align_y", Variant::Bool(true)),
            ("mesh", Variant::from("capsule")),
            ("height", number(size * 6.0)),
            ("radius", number(size)),
            ("scale_amount_min", number(0.25)),
            ("scale_amount_max", number(1.0)),
            ("scale_end", number(0.3)),
            ("cast_shadow", Variant::Int(0)),
            ("albedo", Variant::Color(Color::new(0.9, 0.95, 0.97, 1.0))),
            ("roughness", number(0.35)),
            // Light goes through them, so they are never dark.
            ("emission", Variant::Color(Color::new(0.2, 0.23, 0.25, 1.0))),
            ("seed", Variant::Int((time * 60.0) as i64)),
        ] {
            let _ = tree.set_property(drops, key, value);
        }
    }

    /// Starts again in another scene.
    pub(crate) fn clear(&mut self) {
        *self = Splashes::default();
    }
}
