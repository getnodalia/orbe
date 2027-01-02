// SPDX-License-Identifier: MIT
//! What is seen only from so near or so far: a rich model that gives its place to a plain one, the
//! grass of a field that ends before the hills do, or the lamps of a city that go out one by one.

use crate::light::{Light, LightKind, MAX_LIGHTS};
use crate::scene::{float, thin, Object, Scene3d};
use orbe_core::{Handle, Variant};
use orbe_math::Vec3;
use orbe_scene::{Node, SceneTree};
use std::collections::HashMap;

/// From how near and how far a node is seen.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seen {
    /// It is seen from here on; 0 for from the camera on.
    begin: f32,
    /// And up to here; 0 for any distance.
    end: f32,
    /// How much before and after each of them it comes and goes little by little.
    margins: [f32; 2],
}

impl Seen {
    fn of(tree: &SceneTree, h: Handle<Node>) -> Option<Seen> {
        let number = |key: &str| float(tree, h, key).unwrap_or(0.0).max(0.0);
        let begin = number("visibility_range_begin");
        let end = number("visibility_range_end");
        if begin <= 0.0 && end <= 0.0 {
            return None;
        }
        // Only a node that is told to fades; the others come and go at once.
        let fades = matches!(
            tree.property(h, "visibility_range_fade_mode"),
            Some(Variant::Int(1 | 2))
        );
        let margins = [
            "visibility_range_begin_margin",
            "visibility_range_end_margin",
        ];
        Some(Seen {
            begin,
            end,
            margins: margins.map(|key| if fades { number(key) } else { 0.0 }),
        })
    }

    /// How much there is of it at `away`, from 0 to 1.
    fn left(&self, away: f32) -> f32 {
        let past = |edge: f32, margin: f32| {
            if margin > 0.0 {
                ((away - edge + margin) / (2.0 * margin)).clamp(0.0, 1.0)
            } else {
                f32::from(u8::from(away >= edge))
            }
        };
        let [near, far] = self.margins;
        let come = if self.begin > 0.0 {
            past(self.begin, near)
        } else {
            1.0
        };
        let gone = if self.end > 0.0 {
            past(self.end, far)
        } else {
            0.0
        };
        come * (1.0 - gone)
    }
}

/// How much there is, from 0 to 1, of `object` of the scene `tree` when it is looked at from `eye`.
pub fn left_from(tree: &SceneTree, object: &Object, eye: Vec3) -> f32 {
    let seen = object.source.and_then(|h| Seen::of(tree, h));
    seen.map_or(1.0, |seen| seen.left(middle(object, eye)))
}

/// How far the middle of an object is from `eye`.
fn middle(object: &Object, eye: Vec3) -> f32 {
    let [low, .., high] = object.box_corners();
    ((low + high) * 0.5 - eye).length()
}

/// Leaves in `scene`, read from `tree`, only what is to be seen from as far as its camera is: the
/// things whose `visibility_range_…` it is in, and the lights that are not gone with the distance.
/// Of more than [`MAX_LIGHTS`] it keeps the suns and the nearest ones.
pub fn by_distance(tree: &SceneTree, scene: &mut Scene3d) {
    let Some(camera) = &scene.camera else { return };
    let eye = camera.stand();
    let mut known: HashMap<Handle<Node>, Option<Seen>> = HashMap::new();
    scene.objects.retain_mut(|object| {
        let Some(h) = object.source else { return true };
        let Some(seen) = known.entry(h).or_insert_with(|| Seen::of(tree, h)) else {
            return true;
        };
        let left = seen.left(middle(object, eye));
        if left > 0.0 && left < 1.0 {
            thin(object, left);
        }
        left > 0.0
    });
    scene.lights.retain_mut(|light| {
        let (Some(far), Some(away)) = (light.far, away(light, eye)) else {
            return true;
        };
        let over = far.over.max(1e-4);
        let left = (1.0 - (away - far.begin) / over).clamp(0.0, 1.0);
        light.energy *= left;
        light.shadows &= away < far.shadow;
        left > 0.0
    });
    if scene.lights.len() > MAX_LIGHTS {
        let mut order: Vec<(f32, usize)> = (scene.lights.iter().enumerate())
            .map(|(i, l)| (away(l, eye).map_or(f32::MIN, |away| away - reach(l)), i))
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut keep = vec![false; scene.lights.len()];
        for (_, i) in order.into_iter().take(MAX_LIGHTS) {
            if let Some(keep) = keep.get_mut(i) {
                *keep = true;
            }
        }
        let mut keep = keep.into_iter();
        scene.lights.retain(|_| keep.next().unwrap_or(false));
    }
}

/// How far a light is from `eye`; a sun is nowhere.
fn away(light: &Light, eye: Vec3) -> Option<f32> {
    match light.kind {
        LightKind::Directional { .. } => None,
        LightKind::Point { position, .. }
        | LightKind::Spot { position, .. }
        | LightKind::Area { position, .. } => Some((position - eye).length()),
    }
}

fn reach(light: &Light) -> f32 {
    match light.kind {
        LightKind::Directional { .. } => 0.0,
        LightKind::Point { range, .. }
        | LightKind::Spot { range, .. }
        | LightKind::Area { range, .. } => range,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{prepare, Blend, Orbit};

    /// A scene with a camera at the origin and a node `away` in front of it.
    fn scene(kind: &str, away: f32) -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let root = t.root();
        t.add_child(root, "Eye", "Camera3D").unwrap();
        let n = t.add_child(root, "N", kind).unwrap();
        put(&mut t, n, away);
        (t, n)
    }

    fn put(t: &mut SceneTree, n: Handle<Node>, away: f32) {
        let at = Variant::Vec3(Vec3::new(0.0, 0.0, -away));
        t.set_property(n, "position", at).unwrap();
    }

    fn set(t: &mut SceneTree, n: Handle<Node>, all: &[(&str, f64)]) {
        for (key, v) in all {
            t.set_property(n, key, Variant::Float(*v)).unwrap();
        }
    }

    #[test]
    fn a_thing_is_seen_only_within_its_range() {
        let (mut t, n) = scene("MeshInstance3D", 5.0);
        t.set_property(n, "mesh", Variant::from("cube")).unwrap();
        set(
            &mut t,
            n,
            &[
                ("visibility_range_begin", 10.0),
                ("visibility_range_end", 20.0),
                ("visibility_range_end_margin", 2.0),
            ],
        );
        let seen = |t: &SceneTree| prepare(t, &Orbit::default(), false).objects;
        for (away, there) in [(5.0, 0), (10.0, 1), (19.9, 1), (20.1, 0)] {
            put(&mut t, n, away);
            assert_eq!(seen(&t).len(), there, "{away}");
        }
        // Told to, it goes little by little.
        t.set_property(n, "visibility_range_fade_mode", Variant::Int(1))
            .unwrap();
        for (away, left) in [(17.0, 1.0), (19.0, 0.75), (20.0, 0.5), (21.5, 0.125)] {
            put(&mut t, n, away);
            let [one] = seen(&t).try_into().unwrap();
            assert!((one.material.albedo.a - left).abs() < 1e-4, "{away}");
            assert_eq!(one.skin.blend == Blend::Opaque, left == 1.0);
        }
        put(&mut t, n, 22.1);
        assert!(seen(&t).is_empty());

        // A flat view of the editor stands far behind, and counts from where it turns around.
        let mut orbit = Orbit::default();
        for flat in [false, true] {
            orbit.set_flat(flat);
            for (away, there) in [(0.0, 0), (30.0, 0)] {
                put(&mut t, n, away);
                assert_eq!(prepare(&t, &orbit, true).objects.len(), there, "{away}");
            }
            let ahead = orbit.camera().stand() + Vec3::new(0.0, 15.0, 0.0);
            t.set_property(n, "position", Variant::Vec3(ahead)).unwrap();
            assert_eq!(prepare(&t, &orbit, true).objects.len(), 1, "{flat}");
        }
    }

    #[test]
    fn a_lamp_goes_out_with_the_distance_and_its_shadow_before() {
        let (mut t, n) = scene("OmniLight3D", 35.0);
        for key in ["distance_fade_enabled", "shadow_enabled"] {
            t.set_property(n, key, Variant::Bool(true)).unwrap();
        }
        set(&mut t, n, &[("distance_fade_shadow", 42.0)]);
        let mut at = |away: f32| {
            put(&mut t, n, away);
            let lights = prepare(&t, &Orbit::default(), false).lights;
            lights.first().map(|l| (l.energy, l.shadows))
        };
        assert_eq!(at(35.0), Some((1.0, true)));
        assert_eq!(at(45.0), Some((0.5, false)));
        assert_eq!(at(51.0), None);
    }

    #[test]
    fn of_too_many_lights_the_suns_and_the_nearest_shine() {
        let (mut t, _) = scene("DirectionalLight3D", 0.0);
        let root = t.root();
        for i in 0..MAX_LIGHTS + 30 {
            let n = t.add_child(root, &format!("L{i}"), "OmniLight3D").unwrap();
            put(&mut t, n, 500.0 - i as f32);
        }
        // A far one that reaches the camera counts as near.
        let big = t.child_named(root, "L0").unwrap();
        set(&mut t, big, &[("omni_range", 600.0)]);
        let lights = prepare(&t, &Orbit::default(), false).lights;
        assert_eq!(lights.len(), MAX_LIGHTS);
        assert!(matches!(lights[0].kind, LightKind::Directional { .. }));
        let far = |l: &Light| away(l, Vec3::ZERO).unwrap();
        assert_eq!((far(&lights[1]), far(&lights[2])), (500.0, 468.0));
    }
}
