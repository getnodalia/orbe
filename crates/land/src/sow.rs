// SPDX-License-Identifier: MIT
//! Plants scattered over a terrain (`Scatter3D` nodes right under a `Terrain3D`).
//!
//! Where each one stands follows from the numbers of its node alone, so the renderer and the
//! runtime agree on it without keeping a list, and only what is near is ever worked out. The
//! properties are:
//!
//! - `plant`: what is sown when no `MeshInstance3D` under the node says it, see [`Plant`];
//! - `density`: how many there are in 100 square metres of the best ground (300);
//! - `seed`: another number scatters them another way;
//! - `grounds`: the layers of ground they grow on, one bit each (the first);
//! - `steepest`: the steepest ground they stand on, in degrees (35);
//! - `lowest`, `highest`: between which heights of the terrain they grow, in metres;
//! - `size`, `size_variety`: how large they are, and how much that changes from one to another;
//! - `clumps`: how much they gather in patches, from 0 to 1;
//! - `lean`: how much they follow the slope, from 0 (upright) to 1;
//! - `distance`: how far from the camera they are drawn, in metres (60).

use crate::shape::{chance, ease, rough};
use crate::{Land, LAYERS, TALLEST};
use orbe_core::{Handle, Variant};
use orbe_math::Vec3;
use orbe_scene::{Node, SceneTree};
use std::hash::{Hash, Hasher};

/// The kind of the nodes that scatter plants.
pub const SCATTER: &str = "Scatter3D";

/// Most plants in 100 square metres.
pub const DENSEST: f32 = 4000.0;
/// About how many plants a tile has.
const IN_A_TILE: f32 = 220.0;
/// How small and how large a tile may be, in metres.
const TILES: (f32, f32) = (4.0, 64.0);
/// Most places of a tile along each side.
const MOST_ALONG: usize = 64;

/// What grows when no mesh says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Plant {
    /// Tufts of grass, about half a metre high.
    #[default]
    Grass,
    /// Flowers on thin stems.
    Flowers,
    /// Round bushes of about a metre.
    Bush,
    /// Trees with a round crown, about six metres high.
    Tree,
    /// Firs, about nine metres high.
    Fir,
    /// Stones.
    Stone,
}

impl Plant {
    /// Every one, in the order of the `plant` property.
    pub const ALL: [Plant; 6] = [
        Plant::Grass,
        Plant::Flowers,
        Plant::Bush,
        Plant::Tree,
        Plant::Fir,
        Plant::Stone,
    ];

    /// The radius and the height of what a body cannot walk through, at size 1.
    pub fn trunk(self) -> Option<(f32, f32)> {
        match self {
            Plant::Grass | Plant::Flowers | Plant::Bush => None,
            Plant::Tree => Some((0.24, 3.0)),
            Plant::Fir => Some((0.22, 3.0)),
            Plant::Stone => Some((0.45, 0.9)),
        }
    }
}

/// One plant, in the terrain's own space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sown {
    /// Where it stands.
    pub at: Vec3,
    /// Which way it grows.
    pub up: Vec3,
    /// How it is turned, in radians.
    pub turn: f32,
    /// How large it is.
    pub size: f32,
    /// A number of its own, from 0 up to 1.
    pub own: f32,
}

/// How plants are scattered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scatter {
    /// What is sown when no mesh says it.
    pub plant: Plant,
    /// How many there are in 100 square metres of the best ground.
    pub density: f32,
    /// What chance begins with.
    pub seed: u32,
    /// The layers they grow on, one bit each.
    pub layers: u32,
    /// The steepest ground they stand on, in degrees.
    pub steepest: f32,
    /// From which to which height they grow.
    pub heights: (f32, f32),
    /// How large they are.
    pub size: f32,
    /// How much that changes, from 0 to 1.
    pub variety: f32,
    /// How much they gather, from 0 to 1.
    pub clumps: f32,
    /// How much they follow the slope, from 0 to 1.
    pub lean: f32,
    /// How far they are drawn, in metres.
    pub distance: f32,
}

impl Default for Scatter {
    fn default() -> Scatter {
        Scatter {
            plant: Plant::Grass,
            density: 1200.0,
            seed: 1,
            layers: 1,
            steepest: 35.0,
            heights: (-TALLEST, TALLEST),
            size: 1.0,
            variety: 0.4,
            clumps: 0.4,
            lean: 0.5,
            distance: 60.0,
        }
    }
}

impl Hash for Scatter {
    /// All but how far they are drawn, which moves none of them.
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.plant, self.seed, self.layers).hash(state);
        for v in [
            self.density,
            self.steepest,
            self.heights.0,
            self.heights.1,
            self.size,
            self.variety,
            self.clumps,
            self.lean,
        ] {
            v.to_bits().hash(state);
        }
    }
}

impl Scatter {
    /// What the node `h` says.
    pub fn of(tree: &SceneTree, h: Handle<Node>) -> Scatter {
        let usual = Scatter::default();
        let number = |key: &str, or: f32, low: f32, high: f32| {
            let said = match tree.property(h, key) {
                Some(Variant::Float(f)) => *f as f32,
                Some(Variant::Int(i)) => *i as f32,
                _ => or,
            };
            if said.is_finite() {
                said.clamp(low, high)
            } else {
                or
            }
        };
        let whole = |key: &str, or: i64| match tree.property(h, key) {
            Some(Variant::Int(i)) => *i,
            Some(Variant::Float(f)) => *f as i64,
            _ => or,
        };
        let plant = usize::try_from(whole("plant", 0)).ok();
        Scatter {
            plant: plant
                .and_then(|i| Plant::ALL.get(i).copied())
                .unwrap_or_default(),
            density: number("density", usual.density, 0.0, DENSEST),
            seed: whole("seed", 1) as u32,
            layers: whole("grounds", 1) as u32 & ((1 << LAYERS) - 1),
            steepest: number("steepest", usual.steepest, 0.0, 90.0),
            heights: (
                number("lowest", -TALLEST, -TALLEST, TALLEST),
                number("highest", TALLEST, -TALLEST, TALLEST),
            ),
            size: number("size", usual.size, 0.01, 100.0),
            variety: number("size_variety", usual.variety, 0.0, 1.0),
            clumps: number("clumps", usual.clumps, 0.0, 1.0),
            lean: number("lean", usual.lean, 0.0, 1.0),
            distance: number("distance", usual.distance, 1.0, 10_000.0),
        }
    }

    /// How many tiles a terrain of `side` metres is sown by along each side, and how long each is.
    pub fn tiles(&self, side: f32) -> (usize, f32) {
        let wish = (IN_A_TILE * 100.0 / self.density.max(1e-3)).sqrt();
        let many = (side / wish.clamp(TILES.0, TILES.1))
            .round()
            .clamp(1.0, 32_768.0);
        (many as usize, side / many)
    }

    /// The plants of the tile `(i, j)` of a terrain of `side` metres, only the first `share` of
    /// them (from 0 to 1): a smaller share is always part of a larger one.
    pub fn sow(&self, land: &Land, side: f32, (i, j): (usize, usize), share: f32) -> Vec<Sown> {
        let (_, long) = self.tiles(side);
        let wanted = self.density * long * long / 100.0;
        if wanted <= 0.0 || self.layers == 0 || self.heights.0 > self.heights.1 {
            return Vec::new();
        }
        let along = (wanted.sqrt().ceil() as usize).clamp(1, MOST_ALONG);
        let kept = (wanted / (along * along) as f32).min(1.0);
        let (step, half) = (long / along as f32, side * 0.5);
        let cell = side / land.cells() as f32;
        // Patches are a few plants wide, and never so small that they look like noise.
        let apart = (100.0 / self.density.max(1e-3)).sqrt();
        let patch = (0.07 / apart.max(0.4)).clamp(0.003, 0.2);
        let level = self.steepest.to_radians().cos();
        let mut out = Vec::new();
        for n in 0..along * along {
            let (x, z) = (i * along + n % along, j * along + n / along);
            let any = |what: u32| {
                let seed = self.seed.wrapping_mul(0x1F_123B).wrapping_add(what * 7919);
                chance(x as i32, z as i32, seed)
            };
            if any(1) >= share || any(2) >= kept {
                continue;
            }
            let px = (x as f32 + any(3)) * step;
            let pz = (z as f32 + any(4)) * step;
            if px > side || pz > side {
                continue;
            }
            let (cx, cz) = (px / cell, pz / cell);
            let mut much = 1.0;
            if self.clumps > 0.0 {
                let there = ease(rough(px * patch, pz * patch, self.seed ^ 0x5EED, 3) * 2.6 + 0.45);
                much *= 1.0 + (there - 1.0) * self.clumps;
            }
            let [b, c, d] = land.mixed(cx, cz);
            let shares = [(1.0 - b - c - d).max(0.0), b, c, d];
            let grows = shares.iter().enumerate();
            much *= grows
                .filter(|(n, _)| self.layers & (1 << n) != 0)
                .map(|(_, v)| v)
                .sum::<f32>();
            // A few stray blades on the edge of a path do it no good.
            if any(5) >= (much * 1.25 - 0.12) {
                continue;
            }
            if land.missing(cx, cz) {
                continue;
            }
            let high = land.drawn(cx, cz);
            if !(self.heights.0..=self.heights.1).contains(&high) {
                continue;
            }
            let rise =
                |dx: f32, dz: f32| land.smooth(cx - dx, cz - dz) - land.smooth(cx + dx, cz + dz);
            let faces = Vec3::new(rise(0.5, 0.0), cell, rise(0.0, 0.5))
                .normalized()
                .unwrap_or(Vec3::Y);
            if faces.y < level - 1e-4 {
                continue;
            }
            let grown = 1.0 + self.variety * (any(6) * 1.3 - 0.75);
            out.push(Sown {
                at: Vec3::new(px - half, high, pz - half),
                up: Vec3::Y
                    .lerp(faces, self.lean)
                    .normalized()
                    .unwrap_or(Vec3::Y),
                turn: any(7) * std::f32::consts::TAU,
                size: self.size * grown.max(0.15),
                own: any(8),
            });
        }
        out
    }
}

/// The terrain that the node `h` scatters over: the one right above it.
pub fn sown_on(tree: &SceneTree, h: Handle<Node>) -> Option<Handle<Node>> {
    let node = tree.node(h).filter(|n| n.kind() == SCATTER)?;
    let above = node.parent()?;
    (tree.node(above)?.kind() == crate::KIND).then_some(above)
}

/// Whether `h` is a mesh that a [`SCATTER`] sows instead of its own plants.
pub fn is_seed(tree: &SceneTree, h: Handle<Node>) -> bool {
    let Some(node) = tree.node(h) else {
        return false;
    };
    let under = node.parent().and_then(|p| tree.node(p));
    node.kind() == "MeshInstance3D" && under.is_some_and(|p| p.kind() == SCATTER)
}

/// The meshes that the scatter `h` sows, if it has any.
pub fn seeds(tree: &SceneTree, h: Handle<Node>) -> Vec<Handle<Node>> {
    let all = tree.node(h).map(|n| n.children().to_vec());
    let mut all = all.unwrap_or_default();
    all.retain(|&c| {
        let hidden = matches!(tree.property(c, "visible"), Some(Variant::Bool(false)));
        is_seed(tree, c) && !hidden
    });
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Stroke, Tool};

    fn all(scatter: &Scatter, land: &Land, side: f32) -> Vec<Sown> {
        let (many, _) = scatter.tiles(side);
        (0..many)
            .flat_map(|j| (0..many).map(move |i| (i, j)))
            .flat_map(|tile| scatter.sow(land, side, tile, 1.0))
            .collect()
    }

    fn even() -> Scatter {
        Scatter {
            clumps: 0.0,
            ..Scatter::default()
        }
    }

    #[test]
    fn there_are_as_many_as_asked_for_and_always_the_same() {
        let land = Land::flat(64);
        for density in [0.5, 4.0, 300.0, 1500.0] {
            let scatter = Scatter { density, ..even() };
            let plants = all(&scatter, &land, 100.0);
            let wanted = density * 100.0;
            let many = plants.len() as f32;
            let off = (wanted.sqrt() * 3.0).max(wanted * 0.05);
            assert!((many - wanted).abs() < off, "{density}: {many}");
            assert_eq!(plants, all(&scatter, &land, 100.0));
            let other = Scatter { seed: 2, ..scatter };
            assert_ne!(plants, all(&other, &land, 100.0));
            assert!(plants
                .iter()
                .all(|p| p.at.x.abs() <= 50.0 && p.at.z.abs() <= 50.0));
        }
    }

    #[test]
    fn a_share_is_part_of_the_whole() {
        let (land, scatter) = (Land::flat(64), even());
        let whole = scatter.sow(&land, 64.0, (1, 2), 1.0);
        let half = scatter.sow(&land, 64.0, (1, 2), 0.5);
        assert!(half.len() * 3 > whole.len() && half.len() * 2 < whole.len() * 3 / 2);
        assert!(half.iter().all(|p| whole.contains(p)));
    }

    #[test]
    fn they_grow_on_their_ground_and_not_where_it_is_steep_or_high() {
        let mut land = Land::flat(64);
        let dab = |x: f32, tool: Tool| Stroke {
            at: Vec3::new(x, 0.0, 0.0),
            radius: 14.0,
            tool,
        };
        for _ in 0..6 {
            land.brush(&dab(-16.0, Tool::Paint { layer: 1, by: 1.0 }), 64.0);
        }
        land.brush(&dab(16.0, Tool::Raise(14.0)), 64.0);
        let scatter = Scatter {
            steepest: 30.0,
            heights: (-1.0, 10.0),
            ..even()
        };
        let plants = all(&scatter, &land, 64.0);
        let near = |p: &Sown, x: f32, r: f32| (p.at.x - x).hypot(p.at.z) < r;
        assert!(!plants.iter().any(|p| near(p, -16.0, 4.0)), "on a path");
        assert!(!plants.iter().any(|p| p.at.y > 10.0), "on the top");
        assert!(plants.iter().any(|p| near(p, 16.0, 13.9)), "at the foot");
        // Half way up it is steep.
        let ring = |p: &&Sown| (6.0..8.0).contains(&(p.at.x - 16.0).hypot(p.at.z));
        assert_eq!(plants.iter().filter(ring).count(), 0);
        for p in &plants {
            assert_eq!(Some(p.at.y), land.height(p.at, 64.0));
        }
        let path = Scatter {
            layers: 2,
            ..scatter
        };
        let plants = all(&path, &land, 64.0);
        assert!(!plants.is_empty() && plants.iter().all(|p| near(p, -16.0, 14.0)));
    }

    #[test]
    fn they_gather_in_patches_when_told_to() {
        let land = Land::flat(64);
        let spread = |clumps: f32| {
            let scatter = Scatter { clumps, ..even() };
            let (many, _) = scatter.tiles(100.0);
            let counts: Vec<f32> = (0..many * many)
                .map(|n| scatter.sow(&land, 100.0, (n % many, n / many), 1.0).len() as f32)
                .collect();
            let mean = counts.iter().sum::<f32>() / counts.len() as f32;
            let off = counts.iter().map(|c| (c - mean).powi(2)).sum::<f32>();
            (off / counts.len() as f32).sqrt() / mean
        };
        assert!(
            spread(1.0) > spread(0.0) * 2.0,
            "{} {}",
            spread(1.0),
            spread(0.0)
        );
    }

    #[test]
    fn hostile_numbers_do_no_harm() {
        let mut t = SceneTree::new("W", "Node3D").unwrap();
        let ground = t.add_child(t.root(), "G", crate::KIND).unwrap();
        let h = t.add_child(ground, "S", SCATTER).unwrap();
        for bad in [f64::NAN, f64::INFINITY, -1e300, 1e300, 0.0] {
            for key in [
                "density", "size", "steepest", "lowest", "highest", "clumps", "lean",
            ] {
                t.set_property(h, key, Variant::Float(bad)).unwrap();
            }
            t.set_property(h, "plant", Variant::Float(bad)).unwrap();
            let scatter = Scatter::of(&t, h);
            for side in [1.0, 128.0, 100_000.0] {
                let plants = scatter.sow(&Land::flat(64), side, (0, 0), 1.0);
                assert!(plants.len() <= MOST_ALONG * MOST_ALONG);
                assert!(plants
                    .iter()
                    .all(|p| p.at.is_finite() && p.size.is_finite()));
            }
        }
        assert_eq!(sown_on(&t, h), Some(ground));
        let seed = t.add_child(h, "M", "MeshInstance3D").unwrap();
        assert!(is_seed(&t, seed) && seeds(&t, h) == [seed]);
        assert!(!is_seed(&t, ground) && sown_on(&t, ground).is_none());
    }
}
