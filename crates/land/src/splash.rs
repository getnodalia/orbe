// SPDX-License-Identifier: MIT
//! Rings that spread over a `Water3D` from where something fell in it. The water keeps the last
//! few as the game goes on, and they are drawn from the time of the scene alone.

use orbe_core::{Handle, Variant};
use orbe_scene::{Node, SceneTree};

/// How many rings a water shows at once.
pub const SPLASHES: usize = 3;
/// Where the water keeps them, the latest first.
const KEYS: [&str; SPLASHES] = ["splash_1", "splash_2", "splash_3"];

/// A ring on the water.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Splash {
    /// Where it began, in the scene.
    pub x: f32,
    /// See `x`.
    pub z: f32,
    /// When, in seconds of the scene.
    pub time: f32,
    /// How high it was then, in metres.
    pub tall: f32,
}

impl Splash {
    /// The rings the water `h` keeps, the latest first. Whoever draws them knows which are over.
    pub fn all(tree: &SceneTree, h: Handle<Node>) -> Vec<Splash> {
        let read = |key: &&str| match tree.property(h, key) {
            Some(Variant::Array(all)) => {
                let number = |i: usize| match all.get(i) {
                    Some(Variant::Float(f)) if f.is_finite() => Some(*f as f32),
                    _ => None,
                };
                Some(Splash {
                    x: number(0)?,
                    z: number(1)?,
                    time: number(2)?,
                    tall: number(3)?,
                })
            }
            _ => None,
        };
        KEYS.iter().filter_map(read).collect()
    }

    /// Adds it to the water `h`, in the place of the oldest.
    pub fn add(self, tree: &mut SceneTree, h: Handle<Node>) {
        for (to, from) in KEYS.iter().skip(1).zip(KEYS).rev() {
            if let Some(before) = tree.property(h, from).cloned() {
                let _ = tree.set_property(h, to, before);
            }
        }
        let all = [self.x, self.z, self.time, self.tall];
        let all = all.map(|v| Variant::Float(f64::from(v))).to_vec();
        if let Some(first) = KEYS.first() {
            let _ = tree.set_property(h, first, Variant::Array(all));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_water_keeps_the_latest_rings() {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let h = t.add_child(t.root(), "Sea", crate::WATER).unwrap();
        assert!(Splash::all(&t, h).is_empty());
        let ring = |i: i32| Splash {
            x: i as f32 * 2.0,
            z: -i as f32,
            time: i as f32,
            tall: 0.25,
        };
        ring(0).add(&mut t, h);
        assert_eq!(Splash::all(&t, h), [ring(0)]);
        (1..5).for_each(|i| ring(i).add(&mut t, h));
        assert_eq!(Splash::all(&t, h), [ring(4), ring(3), ring(2)]);
        t.set_property(h, "splash_1", Variant::Array(vec![Variant::Nil]))
            .unwrap();
        assert_eq!(Splash::all(&t, h), [ring(3), ring(2)]);
    }
}
