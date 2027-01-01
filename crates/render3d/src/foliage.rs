// SPDX-License-Identifier: MIT
//! The shapes of the plants a `Scatter3D` sows by itself, made here triangle by triangle.
//!
//! Their picture coordinates are not for a picture: across goes what a part is (see
//! `plants.paint`), and up how high it is, from 0 on the ground to 1 at the top.

use crate::mesh::Mesh;
use orbe_land::Plant;
use orbe_math::Vec3;
use std::f32::consts::TAU;
use std::sync::{Arc, OnceLock};

/// How many shapes each plant has, so a field does not repeat itself.
pub(crate) const SHAPES: usize = 3;
/// How many times each is made, each time with less detail.
pub(crate) const FINENESS: usize = 3;

const LEAF: f32 = 0.0;
const BARK: f32 = 1.0;
const PETAL: f32 = 2.0;
const MIDDLE: f32 = 3.0;
const STONE: f32 = 4.0;

/// How high a plant is at size 1, in metres.
pub(crate) fn height(plant: Plant) -> f32 {
    match plant {
        Plant::Grass => 0.5,
        Plant::Flowers => 0.55,
        Plant::Bush => 1.2,
        Plant::Tree => 6.2,
        Plant::Fir => 9.0,
        Plant::Stone => 0.8,
    }
}

/// The shapes of `plant`, `rough` times simpler than the finest.
pub(crate) fn shapes(plant: Plant, rough: usize) -> &'static [Arc<Mesh>] {
    type All = Vec<Vec<Arc<Mesh>>>;
    static MADE: OnceLock<All> = OnceLock::new();
    let all = MADE.get_or_init(|| {
        let each = Plant::ALL
            .into_iter()
            .flat_map(|p| (0..FINENESS).map(move |f| (p, f)));
        each.map(|(plant, rough)| {
            (0..SHAPES)
                .filter_map(|n| Maker::new(plant, n as u32).grow(plant, rough).finish())
                .collect()
        })
        .collect()
    });
    let plant = Plant::ALL.iter().position(|p| *p == plant).unwrap_or(0);
    all.get(plant * FINENESS + rough.min(FINENESS - 1))
        .map_or(&[], Vec::as_slice)
}

/// A mesh being made.
struct Maker {
    places: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<[f32; 2]>,
    corners: Vec<u32>,
    /// How high the whole is.
    tall: f32,
    chance: u32,
}

/// A rounded lump.
struct Lump {
    middle: Vec3,
    half: Vec3,
    rings: usize,
    sides: usize,
    /// How much its surface goes in and out.
    bumps: f32,
    part: f32,
}

fn round(turn: f32) -> Vec3 {
    Vec3::new(turn.cos(), 0.0, turn.sin())
}

fn stretched(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x * b.x, a.y * b.y, a.z * b.z)
}

impl Maker {
    fn new(plant: Plant, shape: u32) -> Maker {
        Maker {
            places: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            corners: Vec::new(),
            tall: height(plant),
            chance: (shape + 1).wrapping_mul(0x9E37_79B1)
                ^ (plant as u32).wrapping_mul(0x5851_F42D),
        }
    }

    /// The next number by chance, between `low` and `high`.
    fn any(&mut self, low: f32, high: f32) -> f32 {
        let mut x = self.chance.max(1);
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.chance = x;
        low + (high - low) * ((x >> 8) as f32 / (1 << 24) as f32)
    }

    fn corner(&mut self, place: Vec3, normal: Vec3, part: f32) -> u32 {
        let at = self.places.len() as u32;
        self.places.push(place);
        self.normals.push(normal.normalized().unwrap_or(Vec3::Y));
        let high = (place.y / self.tall).clamp(0.0, 1.0);
        self.uvs.push([part, high]);
        at
    }

    fn finish(self) -> Option<Arc<Mesh>> {
        Mesh::new(self.places, self.normals, self.corners)
            .and_then(|m| m.with_uvs(self.uvs))
            .ok()
            .map(Arc::new)
    }

    /// A blade that rises from `root` and bends over towards `way`.
    fn blade(&mut self, root: Vec3, way: Vec3, (tall, wide): (f32, f32), bend: f32, rough: usize) {
        let side = Vec3::new(-way.z, 0.0, way.x) * (wide * 0.5);
        let up = Vec3::Y + way * 0.25;
        let at = |t: f32| {
            root + Vec3::Y * (tall * (t - bend * 0.25 * t * t)) + way * (bend * tall * t * t)
        };
        let tip = self.corner(at(1.0), up, LEAF);
        let low = [-1.0, 1.0].map(|s| self.corner(root + side * s, up, LEAF));
        let [a, b] = low;
        if rough > 0 {
            self.corners.extend([a, b, tip]);
            return;
        }
        let [c, d] = [-1.0, 1.0].map(|s| self.corner(at(0.55) + side * (s * 0.75), up, LEAF));
        self.corners.extend([a, b, d, a, d, c, c, d, tip]);
    }

    /// A round stem or trunk from `from` to `to`.
    fn stem(&mut self, from: Vec3, to: Vec3, (low, high): (f32, f32), sides: usize, part: f32) {
        let sides = sides.max(3);
        let first = self.places.len() as u32;
        for i in 0..=sides {
            let out = round(i as f32 / sides as f32 * TAU);
            self.corner(from + out * low, out, part);
            self.corner(to + out * high, out, part);
        }
        for i in 0..sides as u32 {
            let a = first + i * 2;
            self.corners.extend([a, a + 1, a + 2, a + 2, a + 1, a + 3]);
        }
    }

    /// How far out a lump goes one way.
    fn bump(way: Vec3, seed: f32) -> f32 {
        (way.x * 3.1 + seed).sin() * (way.y * 2.7 + seed * 1.7).cos()
            + (way.z * 4.3 + seed * 2.3).sin() * 0.6
    }

    fn lump(&mut self, lump: &Lump) {
        let seed = self.any(0.0, 50.0);
        let (rings, sides) = (lump.rings.max(2), lump.sides.max(3));
        let first = self.places.len() as u32;
        for r in 0..=rings {
            let down = r as f32 / rings as f32 * std::f32::consts::PI;
            for s in 0..=sides {
                let out = round(s as f32 / sides as f32 * TAU) * down.sin() + Vec3::Y * down.cos();
                let far = 1.0 + lump.bumps * Maker::bump(out, seed);
                let place = lump.middle + stretched(out, lump.half) * far;
                self.corner(place, out, lump.part);
            }
        }
        let across = sides as u32 + 1;
        for r in 0..rings as u32 {
            for s in 0..sides as u32 {
                let a = first + r * across + s;
                let (b, c) = (a + 1, a + across);
                if r > 0 {
                    self.corners.extend([a, b, c]);
                }
                if r + 1 < rings as u32 {
                    self.corners.extend([b, c + 1, c]);
                }
            }
        }
    }

    /// Gives every triangle its own corners, so it shows flat as broken stone does.
    fn facet(&mut self) {
        let corners = std::mem::take(&mut self.corners);
        let places = std::mem::take(&mut self.places);
        self.normals.clear();
        self.uvs.clear();
        for t in corners.as_chunks::<3>().0 {
            let at = |i: usize| t.get(i).and_then(|c| places.get(*c as usize)).copied();
            let (Some(a), Some(b), Some(c)) = (at(0), at(1), at(2)) else {
                continue;
            };
            let normal = (b - a).cross(c - a);
            let new = [a, b, c].map(|p| self.corner(p, normal, STONE));
            self.corners.extend(new);
        }
    }

    /// A skirt of branches around the trunk of a fir, from `top` down and out to `reach`.
    fn skirt(&mut self, top: f32, drop: f32, reach: f32, sides: usize) {
        let turn = self.any(0.0, TAU);
        let tip = self.corner(Vec3::new(0.0, top, 0.0), Vec3::Y, LEAF);
        let first = self.places.len() as u32;
        let points = sides * 2;
        for i in 0..=points {
            let out = round(turn + i as f32 / points as f32 * TAU);
            // Between two branches it goes in and up.
            let far = if i % 2 == 0 { reach } else { reach * 0.66 };
            let low = if i % 2 == 0 { drop } else { drop * 0.72 };
            self.corner(Vec3::Y * (top - low) + out * far, out + Vec3::Y * 0.9, LEAF);
        }
        for i in 0..points as u32 {
            self.corners.extend([tip, first + i + 1, first + i]);
        }
    }

    fn grow(mut self, plant: Plant, rough: usize) -> Maker {
        match plant {
            Plant::Grass => self.tuft([7, 4, 3].get(rough).copied().unwrap_or(3), 0.5, rough),
            Plant::Flowers => self.flowers(rough),
            Plant::Bush => {
                let many = [5, 4, 1].get(rough).copied().unwrap_or(1);
                let (rings, sides) = [(6, 9), (4, 7), (4, 6)]
                    .get(rough)
                    .copied()
                    .unwrap_or((4, 6));
                for i in 0..many {
                    let out = if many == 1 { 0.0 } else { self.any(0.24, 0.4) };
                    let big = if many == 1 { 0.6 } else { self.any(0.34, 0.46) };
                    let turn = i as f32 / many as f32 * TAU + self.any(-0.3, 0.3);
                    let middle = round(turn) * out + Vec3::Y * (big * self.any(0.7, 1.15));
                    self.leaves(middle, Vec3::new(big, big * 0.95, big), (rings, sides));
                }
            }
            Plant::Tree => self.tree(rough),
            Plant::Fir => self.fir(rough),
            Plant::Stone => {
                let half = Vec3::new(
                    self.any(0.45, 0.6),
                    self.any(0.3, 0.45),
                    self.any(0.36, 0.5),
                );
                let (rings, sides) = [(5, 8), (4, 6), (3, 5)]
                    .get(rough)
                    .copied()
                    .unwrap_or((3, 5));
                self.lump(&Lump {
                    middle: Vec3::Y * (half.y * 0.45),
                    half,
                    rings,
                    sides,
                    bumps: 0.14,
                    part: STONE,
                });
                self.facet();
            }
        }
        self
    }

    fn leaves(&mut self, middle: Vec3, half: Vec3, (rings, sides): (usize, usize)) {
        self.lump(&Lump {
            middle,
            half,
            rings,
            sides,
            bumps: 0.07,
            part: LEAF,
        });
    }

    fn tuft(&mut self, blades: usize, tall: f32, rough: usize) {
        for i in 0..blades {
            let way = round(i as f32 / blades as f32 * TAU + self.any(-0.5, 0.5));
            let root = way * self.any(0.0, 0.09);
            let size = (tall * self.any(0.55, 1.0), self.any(0.028, 0.045));
            let bend = self.any(0.12, 0.55);
            self.blade(root, way, size, bend, rough);
        }
    }

    fn flowers(&mut self, rough: usize) {
        let stems = [3, 2, 1].get(rough).copied().unwrap_or(1);
        self.tuft(if rough == 0 { 4 } else { 2 }, 0.3, rough.max(1));
        for i in 0..stems {
            let way = round(i as f32 / stems as f32 * TAU + self.any(-0.6, 0.6));
            let (root, tall) = (way * 0.05, self.any(0.34, 0.5));
            let head = root + way * (tall * 0.25) + Vec3::Y * tall;
            self.blade(root, way, (tall * 1.07, 0.014), 0.25, 1);
            let facing = (Vec3::Y + way * self.any(0.1, 0.6))
                .normalized()
                .unwrap_or(Vec3::Y);
            let across = facing.cross(Vec3::X).normalized().unwrap_or(Vec3::Z);
            let other = facing.cross(across);
            let petals = if rough == 0 { 6 } else { 4 };
            let reach = self.any(0.045, 0.06);
            let ring = |turn: f32, far: f32| (across * turn.cos() + other * turn.sin()) * far;
            let middle = self.corner(head, facing, PETAL);
            for p in 0..petals {
                let turn = p as f32 / petals as f32 * TAU;
                let half = TAU / petals as f32 * 0.42;
                let lift = facing * (reach * 0.25);
                let a = self.corner(head + ring(turn - half, reach * 0.8) + lift, facing, PETAL);
                let b = self.corner(head + ring(turn, reach * 1.15) + lift, facing, PETAL);
                let c = self.corner(head + ring(turn + half, reach * 0.8) + lift, facing, PETAL);
                self.corners.extend([middle, a, b, middle, b, c]);
            }
            if rough == 0 {
                let eye: Vec<u32> = (0..4)
                    .map(|k| {
                        let place = head + ring(k as f32 / 4.0 * TAU, reach * 0.3) + facing * 0.008;
                        self.corner(place, facing, MIDDLE)
                    })
                    .collect();
                if let &[a, b, c, d] = eye.as_slice() {
                    self.corners.extend([a, b, c, a, c, d]);
                }
            }
        }
    }

    fn tree(&mut self, rough: usize) {
        let lean = Vec3::new(self.any(-0.25, 0.25), 3.4, self.any(-0.25, 0.25));
        let sides = [8, 5, 3].get(rough).copied().unwrap_or(3);
        self.stem(Vec3::ZERO - Vec3::Y * 0.3, lean, (0.24, 0.13), sides, BARK);
        let fine = [(7, 11), (5, 7), (4, 6)]
            .get(rough)
            .copied()
            .unwrap_or((4, 6));
        let many = [6, 4, 0].get(rough).copied().unwrap_or(0);
        let big = if many == 0 {
            1.95
        } else {
            self.any(1.35, 1.55)
        };
        let crown = lean + Vec3::Y * 0.9;
        self.leaves(crown, Vec3::new(big, big * 0.95, big), fine);
        for i in 0..many {
            let turn = i as f32 / many as f32 * TAU + self.any(-0.35, 0.35);
            let out = round(turn) * self.any(0.85, 1.2);
            let big = self.any(0.75, 1.1);
            let middle = crown + out + Vec3::Y * self.any(-0.65, 0.75);
            if rough == 0 {
                let from = lean - Vec3::Y * self.any(0.5, 1.1);
                self.stem(from, middle, (0.07, 0.03), 4, BARK);
            }
            self.leaves(middle, Vec3::new(big, big * 0.85, big), fine);
        }
    }

    fn fir(&mut self, rough: usize) {
        let sides = [7, 5, 3].get(rough).copied().unwrap_or(3);
        self.stem(
            Vec3::ZERO - Vec3::Y * 0.3,
            Vec3::Y * 7.6,
            (0.22, 0.04),
            sides,
            BARK,
        );
        let skirts = [8, 6, 4].get(rough).copied().unwrap_or(4);
        let points = [9, 6, 4].get(rough).copied().unwrap_or(4);
        let wide = self.any(1.75, 2.15);
        for i in 0..skirts {
            let t = i as f32 / skirts as f32;
            // From the lowest, wide and heavy, to the tip.
            let reach = wide * (1.0 - t).powf(0.85) * self.any(0.9, 1.08) + 0.12;
            let drop = 1.1 + reach * 0.75;
            let low = 1.15 + t * 7.0;
            self.skirt((low + drop).min(9.0), drop, reach, points);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_plant_has_its_shapes_and_they_get_simpler() {
        for plant in Plant::ALL {
            let mut before = usize::MAX;
            for rough in 0..FINENESS {
                let all = shapes(plant, rough);
                assert_eq!(all.len(), SHAPES, "{plant:?}");
                let corners = all.iter().map(|m| m.indices().len()).max().unwrap();
                assert!(corners < before, "{plant:?} {rough}: {corners}");
                before = corners;
                for mesh in all {
                    let (low, high) = mesh.bounds();
                    assert!(
                        low.y > -0.5 && high.y < height(plant) * 1.1,
                        "{plant:?} {high:?}"
                    );
                    assert!(high.y > height(plant) * 0.5, "{plant:?} {rough} {high:?}");
                }
            }
            assert!(before < 700, "{plant:?}");
        }
        assert_ne!(shapes(Plant::Tree, 0)[0], shapes(Plant::Tree, 0)[1]);
    }

    #[test]
    fn closed_shapes_show_their_outside() {
        for plant in [Plant::Bush, Plant::Stone] {
            let mesh = &shapes(plant, 1)[0];
            let (at, n) = (mesh.positions(), mesh.normals());
            for t in mesh.indices().as_chunks::<3>().0 {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| at[i as usize]);
                let faces = (b - a).cross(c - a);
                assert!(faces.dot(n[t[0] as usize]) >= -1e-6, "{plant:?}");
            }
        }
    }
}
