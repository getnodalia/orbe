// SPDX-License-Identifier: MIT
//! The marks the wheels of vehicles leave where they slide.
//!
//! A `VehicleWheel3D` with `skid_marks` keeps them in `skid_trail`, three vectors for each place
//! it went over: the left edge of the mark, the right one, and how dark it is (`x`, from 0 to 1).
//! Between two places as light as nothing there is no mark.

use orbe_core::{Handle, Variant};
use orbe_math::Vec3;
use orbe_scene::{Node, SceneTree};

const TRAIL: &str = "skid_trail";
/// Whether the last place still moves with the wheel.
const LOOSE: &str = "skid_loose";
/// Most places a wheel remembers; the oldest are the first to go.
const MAX_PLACES: usize = 240;
/// A wheel that slides less than this leaves nothing.
const LEAST: f32 = 0.15;

/// Where a wheel touches the ground, and how it slides there.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Touch {
    /// The middle of the tyre on the ground.
    pub(crate) at: Vec3,
    /// The way out of the ground.
    pub(crate) normal: Vec3,
    /// The way it slides.
    pub(crate) way: Vec3,
    /// How much, from 0 to 1.
    pub(crate) skid: f32,
    /// How wide the tyre is.
    pub(crate) wide: f32,
}

/// Goes on with the mark of `wheel`, or ends it when it does not slide or is in the air.
pub(crate) fn mark(tree: &mut SceneTree, wheel: Handle<Node>, touch: Option<Touch>) {
    let on = orbe_collision::flag(tree, wheel, "skid_marks", false);
    let loose = orbe_collision::flag(tree, wheel, LOOSE, false);
    let touch = touch.filter(|t| on && t.skid > LEAST);
    if touch.is_none() && !loose {
        return;
    }
    let mut trail = match tree.property(wheel, TRAIL) {
        Some(Variant::Array(all)) => all.clone(),
        _ => Vec::new(),
    };
    let dark = touch.map(|t| ((t.skid - LEAST) / (1.0 - LEAST) * 1.5).clamp(0.05, 1.0));
    let place = touch.and_then(|t| {
        let aside = t.normal.cross(t.way).normalized()? * (t.wide * 0.5);
        // Over the ground by a little, or they would be drawn one through the other.
        let at = t.at + t.normal * 0.012;
        (at.is_finite() && aside.is_finite()).then_some((at + aside, at - aside))
    });
    match (place, dark) {
        (Some((left, right)), Some(dark)) => {
            let put = |trail: &mut Vec<Variant>, dark: f32| {
                trail.extend([left, right, Vec3::X * dark].map(Variant::Vec3));
            };
            if loose {
                trail.truncate(trail.len().saturating_sub(3));
            }
            let before = match trail.as_slice() {
                [.., Variant::Vec3(a), Variant::Vec3(b), _] if loose => Some((*a + *b) * 0.5),
                _ => None,
            };
            let gone = before.map(|b| ((left + right) * 0.5 - b).length());
            match gone {
                // It was put somewhere else, or a new mark begins.
                None => put(&mut trail, 0.0),
                Some(gone) if gone > 4.0 => {
                    fade_last(&mut trail);
                    put(&mut trail, 0.0);
                }
                Some(gone) if gone > touch.map_or(0.1, |t| t.wide * 0.6).max(0.02) => {
                    put(&mut trail, dark);
                }
                Some(_) => {}
            }
            put(&mut trail, dark);
        }
        _ => fade_last(&mut trail),
    }
    if trail.len() > MAX_PLACES * 3 {
        trail.drain(..trail.len() - MAX_PLACES * 3);
        // What is left begins as a mark does.
        if let Some(first) = trail.get_mut(2) {
            *first = Variant::Vec3(Vec3::ZERO);
        }
    }
    let _ = tree.set_property(wheel, TRAIL, Variant::Array(trail));
    let _ = tree.set_property(wheel, LOOSE, Variant::Bool(place.is_some()));
}

/// Lets the last place go to nothing, which ends a mark.
fn fade_last(trail: &mut [Variant]) {
    if let Some(last) = trail.last_mut() {
        *last = Variant::Vec3(Vec3::ZERO);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trail(t: &SceneTree, w: Handle<Node>) -> Vec<Vec3> {
        match t.property(w, TRAIL) {
            Some(Variant::Array(all)) => all
                .iter()
                .map(|v| match v {
                    Variant::Vec3(v) => *v,
                    other => panic!("{other:?}"),
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    fn touch(z: f32, skid: f32) -> Option<Touch> {
        Some(Touch {
            at: Vec3::new(0.0, 0.0, z),
            normal: Vec3::Y,
            way: Vec3::Z,
            skid,
            wide: 0.2,
        })
    }

    #[test]
    fn a_wheel_that_slides_leaves_a_mark_with_two_ends() {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let w = t.add_child(t.root(), "W", "VehicleWheel3D").unwrap();
        mark(&mut t, w, touch(0.0, 1.0));
        assert!(trail(&t, w).is_empty(), "only when it is asked to");
        t.set_property(w, "skid_marks", Variant::Bool(true))
            .unwrap();
        mark(&mut t, w, touch(0.0, 0.1));
        assert!(trail(&t, w).is_empty(), "it holds");
        for i in 0..=100 {
            mark(&mut t, w, touch(i as f32 * 0.01, 1.0));
        }
        let all = trail(&t, w);
        let places = all.len() / 3;
        assert!((7..=12).contains(&places), "{places}");
        assert_eq!(all[2], Vec3::ZERO);
        assert!((all[0] - all[1]).length() - 0.2 < 1e-6);
        let last = (all[all.len() - 3] + all[all.len() - 2]) * 0.5;
        assert!((last.z - 1.0).abs() < 1e-5, "it goes to the wheel");
        mark(&mut t, w, None);
        assert_eq!(trail(&t, w).last(), Some(&Vec3::ZERO));
        // A second one does not join the first.
        mark(&mut t, w, touch(3.0, 1.0));
        mark(&mut t, w, touch(3.05, 1.0));
        let all = trail(&t, w);
        assert_eq!(all.len() / 3, places + 2);
        assert_eq!(all[places * 3 + 2], Vec3::ZERO);
    }

    #[test]
    fn it_forgets_the_oldest() {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let w = t.add_child(t.root(), "W", "VehicleWheel3D").unwrap();
        t.set_property(w, "skid_marks", Variant::Bool(true))
            .unwrap();
        for i in 0..1000 {
            mark(&mut t, w, touch(i as f32, 1.0));
        }
        let all = trail(&t, w);
        assert_eq!(all.len(), MAX_PLACES * 3);
        assert_eq!(all[2], Vec3::ZERO);
        mark(&mut t, w, touch(f32::NAN, 1.0));
        assert!(trail(&t, w).iter().all(|v| v.is_finite()));
    }
}
