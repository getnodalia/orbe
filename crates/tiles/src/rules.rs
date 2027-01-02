// SPDX-License-Identifier: MIT
//! What the tiles of a layer's sheet do: which part of them blocks, how they move, what scripts
//! call them and which land they are part of.
//!
//! A layer keeps it in its `tile_rules`, a dictionary with an entry for each tile of the sheet
//! that is not a plain one, named by its column and row (`"3,1"`). Each entry is a dictionary:
//!
//! | Key | Says |
//! |---|---|
//! | `blocks` | `false` for a tile bodies go through, or the corners of the part that blocks: two numbers each, from 0 to 1 across and down the tile. Without it all of the tile blocks |
//! | `one_way` | Whether it only stops what comes down on it |
//! | `frames`, `rate` | How many tiles of the sheet, this one and those to its right, it goes through, and how many a second |
//! | `name` | What scripts call it |
//! | `land`, `joins` | Which land it is part of, from 1 to 8, and on which sides that land goes on: 1 above, 2 above on the right and so on round the clock |
//!
//! Tiles block only in a layer that is `solid`.

use crate::{Cells, COLUMN, FLIP_H, FLIP_V, TRANSPOSE};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_physics::{hulls, OneWay, Piece, Shape};
use orbe_scene::{Node, SceneTree};
use std::collections::{BTreeMap, BTreeSet};

/// The property that holds them.
pub const RULES: &str = "tile_rules";
/// Most tiles of a sheet that have a rule.
pub const MAX_RULES: usize = 16_384;
/// Most corners of the part of a tile that blocks.
pub const MAX_POINTS: usize = 32;
/// Most frames a tile goes through.
pub const MAX_FRAMES: u16 = 256;
/// Frames a second of a tile that says none.
pub const RATE: f32 = 8.0;
/// Most lands of one sheet.
pub const LANDS: u8 = 8;
/// The sides of [`Rule::joins`] in order, as steps across and down.
pub const AROUND: [(i32, i32); 8] = [
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
];
/// The bits of [`Rule::joins`] that are edges; the others are corners.
const EDGES: u8 = 0b0101_0101;

/// The part of a tile that blocks bodies.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Blocks {
    /// All of it.
    #[default]
    Whole,
    /// None of it.
    Nothing,
    /// What is inside these corners, from 0 to 1 across and down the tile.
    Inside(Vec<Vec2>),
}

/// What one tile of a sheet does.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    /// The part that blocks.
    pub blocks: Blocks,
    /// Whether it only stops what comes down on it.
    pub one_way: bool,
    /// How many tiles of the sheet it goes through: this one and those to its right.
    pub frames: u16,
    /// How many of them a second.
    pub rate: f32,
    /// What scripts call it.
    pub name: String,
    /// The land it is part of, or 0.
    pub land: u8,
    /// On which sides that land goes on, a bit for each of [`AROUND`].
    pub joins: u8,
}

impl Default for Rule {
    fn default() -> Rule {
        Rule {
            blocks: Blocks::Whole,
            one_way: false,
            frames: 1,
            rate: RATE,
            name: String::new(),
            land: 0,
            joins: 0,
        }
    }
}

/// The rules of a sheet, by the column and the row of each tile.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules(BTreeMap<(u16, u16), Rule>);

fn number(v: Option<&Variant>) -> Option<f32> {
    let v = match v? {
        Variant::Int(i) => *i as f32,
        Variant::Float(f) => *f as f32,
        _ => return None,
    };
    v.is_finite().then_some(v)
}

fn is(v: Option<&Variant>) -> bool {
    v == Some(&Variant::Bool(true))
}

impl Rule {
    fn read(value: &Variant) -> Rule {
        let mut rule = Rule::default();
        let Variant::Dict(d) = value else {
            return rule;
        };
        rule.blocks = match d.get("blocks") {
            Some(Variant::Bool(false)) => Blocks::Nothing,
            Some(Variant::Array(items)) if items.len() >= 6 => {
                let pairs = items.as_chunks::<2>().0.iter().take(MAX_POINTS);
                let corner = |[x, y]: &[Variant; 2]| {
                    let (x, y) = (number(Some(x))?, number(Some(y))?);
                    Some(Vec2::new(x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)))
                };
                pairs
                    .map(corner)
                    .collect::<Option<Vec<Vec2>>>()
                    .map_or(Blocks::Whole, Blocks::Inside)
            }
            _ => Blocks::Whole,
        };
        rule.one_way = is(d.get("one_way"));
        if let Some(n) = number(d.get("frames")) {
            rule.frames = n.clamp(1.0, f32::from(MAX_FRAMES)) as u16;
        }
        if let Some(n) = number(d.get("rate")).filter(|n| *n > 0.0) {
            rule.rate = n.min(240.0);
        }
        if let Some(Variant::Str(name)) = d.get("name") {
            rule.name.clone_from(name);
        }
        if let Some(n) = number(d.get("land")) {
            rule.land = n.clamp(0.0, f32::from(LANDS)) as u8;
        }
        if let Some(n) = number(d.get("joins")) {
            rule.joins = n.clamp(0.0, 255.0) as u8;
        }
        rule
    }

    /// What is written of it: only what a plain tile does not have.
    fn write(&self) -> Variant {
        let plain = Rule::default();
        let mut d = BTreeMap::new();
        let mut put = |key: &str, set: bool, v: Variant| {
            if set {
                d.insert(key.to_string(), v);
            }
        };
        match &self.blocks {
            Blocks::Whole => {}
            Blocks::Nothing => put("blocks", true, Variant::Bool(false)),
            Blocks::Inside(points) => {
                let flat = points.iter().flat_map(|p| [p.x, p.y]);
                let flat = flat.map(|v| Variant::Float(f64::from(v))).collect();
                put("blocks", true, Variant::Array(flat));
            }
        }
        put("one_way", self.one_way, Variant::Bool(true));
        put(
            "frames",
            self.frames > 1,
            Variant::Int(i64::from(self.frames)),
        );
        put(
            "rate",
            self.rate != plain.rate,
            Variant::Float(f64::from(self.rate)),
        );
        put(
            "name",
            !self.name.is_empty(),
            Variant::Str(self.name.clone()),
        );
        put("land", self.land > 0, Variant::Int(i64::from(self.land)));
        put("joins", self.joins > 0, Variant::Int(i64::from(self.joins)));
        Variant::Dict(d)
    }

    /// The corners of the part that blocks as the tile is turned; none when it does not block.
    fn outline(&self, turned: u16) -> Option<Vec<Vec2>> {
        let all = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        let points = match &self.blocks {
            Blocks::Whole => all.map(|(x, y)| Vec2::new(x, y)).to_vec(),
            Blocks::Nothing => return None,
            Blocks::Inside(points) => points.clone(),
        };
        let turn = |mut p: Vec2| {
            if turned & TRANSPOSE != 0 {
                p = Vec2::new(p.y, p.x);
            }
            if turned & FLIP_H != 0 {
                p.x = 1.0 - p.x;
            }
            if turned & FLIP_V != 0 {
                p.y = 1.0 - p.y;
            }
            p
        };
        Some(points.into_iter().map(turn).collect())
    }
}

/// The land's sides that count: a corner only does where both edges beside it do.
fn settled(joins: u8) -> u8 {
    let has = |i: u32| joins & 1u8.rotate_left(i) != 0;
    let corners = [1u32, 3, 5, 7]
        .into_iter()
        .filter(|&i| has(i) && has(i - 1) && has((i + 1) % 8));
    corners.fold(joins & EDGES, |all, i| all | 1u8.rotate_left(i))
}

/// A number that looks picked at random, always the same for a cell.
fn dice((x, y): (i32, i32)) -> usize {
    let mut v = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    v = (v ^ (v >> 15)).wrapping_mul(0x2C1B_3C6D);
    (v ^ (v >> 12)) as usize
}

impl Rules {
    /// The rules of the layer `h`.
    pub fn of(tree: &SceneTree, h: Handle<Node>) -> Rules {
        let Some(Variant::Dict(d)) = tree.property(h, RULES) else {
            return Rules::default();
        };
        let tile = |key: &str| {
            let (x, y) = key.split_once(',')?;
            let (x, y) = (x.trim().parse().ok()?, y.trim().parse().ok()?);
            (x <= COLUMN && y <= COLUMN).then_some((x, y))
        };
        let read = |(k, v): (&String, &Variant)| Some((tile(k)?, Rule::read(v)));
        Rules(d.iter().take(MAX_RULES).filter_map(read).collect())
    }

    /// The `tile_rules` that hold them, or `None` when every tile is a plain one.
    pub fn encode(&self) -> Option<Variant> {
        let all: BTreeMap<String, Variant> = self
            .0
            .iter()
            .map(|((x, y), rule)| (format!("{x},{y}"), rule.write()))
            .collect();
        (!all.is_empty()).then_some(Variant::Dict(all))
    }

    /// What the tile at a column and a row of the sheet does, however it is turned.
    pub fn get(&self, tile: (u16, u16)) -> Option<&Rule> {
        self.0.get(&(tile.0 & COLUMN, tile.1))
    }

    /// Changes what a tile does. One that ends up plain is forgotten; no more than
    /// [`MAX_RULES`] are kept.
    pub fn change(&mut self, tile: (u16, u16), how: impl FnOnce(&mut Rule)) {
        let tile = (tile.0 & COLUMN, tile.1);
        let mut rule = self.0.get(&tile).cloned().unwrap_or_default();
        how(&mut rule);
        if rule == Rule::default() {
            self.0.remove(&tile);
        } else if self.0.len() < MAX_RULES || self.0.contains_key(&tile) {
            self.0.insert(tile, rule);
        }
    }

    /// The tiles that are not plain ones.
    pub fn all(&self) -> impl Iterator<Item = ((u16, u16), &Rule)> {
        self.0.iter().map(|(at, rule)| (*at, rule))
    }

    /// Whether some tile goes through frames.
    pub fn moves(&self) -> bool {
        self.0.values().any(|r| r.frames > 1)
    }

    /// The land a tile is part of, or 0.
    pub fn land(&self, tile: (u16, u16)) -> u8 {
        self.get(tile).map_or(0, |r| r.land)
    }

    /// The lands that have a tile, in order.
    pub fn lands(&self) -> BTreeSet<u8> {
        let lands = self.0.values().map(|r| r.land);
        lands.filter(|l| *l > 0).collect()
    }

    /// The column a tile is drawn from after `time` seconds.
    pub fn column(&self, tile: (u16, u16), time: f32) -> u16 {
        let column = tile.0 & COLUMN;
        match self.get(tile) {
            Some(rule) if rule.frames > 1 && time.is_finite() => {
                let step = (time.max(0.0) * rule.rate) as u64 % u64::from(rule.frames);
                column.saturating_add(u16::try_from(step).unwrap_or(0))
            }
            _ => column,
        }
    }

    /// The tile of `land` that goes best where the land goes on by the sides `joins`. Of several
    /// for the same place, `at` picks one.
    fn fitting(&self, land: u8, joins: u8, at: (i32, i32)) -> Option<(u16, u16)> {
        let joins = settled(joins);
        let cost = |r: &Rule| {
            let off = settled(r.joins) ^ joins;
            (off & EDGES).count_ones() * 8 + (off & !EDGES).count_ones()
        };
        let of = || self.all().filter(|(_, r)| r.land == land);
        let best = of()
            .map(|(_, r)| (cost(r), settled(r.joins)))
            .min()
            .map(|(_, joins)| joins)?;
        let same: Vec<(u16, u16)> = of()
            .filter(|(_, r)| settled(r.joins) == best)
            .map(|(tile, _)| tile)
            .collect();
        same.get(dice(at) % same.len().max(1)).copied()
    }

    /// Puts `land` in the cells, each with the tile its place asks for, and those next to them
    /// that are of a land of their own with it. Nothing when the sheet has no such land.
    pub fn lay(&self, map: &mut Cells, land: u8, cells: &[(i32, i32)], most: usize) {
        for cell in cells {
            let there = map.get(cell).copied();
            if there.is_some_and(|t| land == self.land(t)) || (there.is_none() && map.len() >= most)
            {
                continue;
            }
            let Some(any) = self.fitting(land, 0, *cell) else {
                return;
            };
            map.insert(*cell, any);
        }
        self.settle(map, cells);
    }

    /// Gives the cells, and those around them, the tile their place asks for, when they are of a
    /// land.
    pub fn settle(&self, map: &mut Cells, cells: &[(i32, i32)]) {
        let next = |(x, y): (i32, i32), (dx, dy): (i32, i32)| {
            Some((x.checked_add(dx)?, y.checked_add(dy)?))
        };
        let mut near: BTreeSet<(i32, i32)> = cells.iter().copied().collect();
        for cell in cells {
            near.extend(AROUND.iter().filter_map(|step| next(*cell, *step)));
        }
        for cell in near {
            let Some(tile) = map.get(&cell).copied() else {
                continue;
            };
            let land = self.land(tile);
            if land == 0 {
                continue;
            }
            let goes_on = |step: &(i32, i32)| {
                next(cell, *step)
                    .and_then(|c| map.get(&c))
                    .is_some_and(|t| self.land(*t) == land)
            };
            let joins = AROUND
                .iter()
                .enumerate()
                .filter(|(_, step)| goes_on(step))
                .fold(0u8, |all, (i, _)| all | 1u8.rotate_left(i as u32));
            let Some(best) = self.fitting(land, joins, cell) else {
                continue;
            };
            let sides = |t| self.get(t).map(|r| settled(r.joins));
            // One of several that go as well stays as it was.
            if sides(best) != sides(tile) {
                map.insert(cell, best);
            }
        }
    }

    /// Makes the three by three tiles from `corner` the edges, the corners and the middle of
    /// `land`, as most sheets draw them.
    pub fn block(&mut self, corner: (u16, u16), land: u8) {
        for row in 0..3u16 {
            for column in 0..3u16 {
                let fits = |(dx, dy): (i32, i32)| {
                    (0..3).contains(&(i32::from(column) + dx))
                        && (0..3).contains(&(i32::from(row) + dy))
                };
                let joins = AROUND
                    .iter()
                    .enumerate()
                    .filter(|(_, step)| fits(**step))
                    .fold(0u8, |all, (i, _)| all | 1u8.rotate_left(i as u32));
                let at = (
                    corner.0.saturating_add(column),
                    corner.1.saturating_add(row),
                );
                self.change(at, |r| (r.land, r.joins) = (land, joins));
            }
        }
    }
}

/// A part of a layer that blocks: how it is shaped and where it is, in the scene's space.
pub type Solid = (Piece, Vec2);

/// The box `outline` is, as its least and its most, if it is one.
fn boxed(outline: &[Vec2]) -> Option<(Vec2, Vec2)> {
    let [a, b, c, d] = outline else { return None };
    let least = Vec2::new(a.x.min(c.x), a.y.min(c.y));
    let most = Vec2::new(a.x.max(c.x), a.y.max(c.y));
    let on = |p: &Vec2| (p.x == least.x || p.x == most.x) && (p.y == least.y || p.y == most.y);
    let square = on(b) && on(d) && b.x + d.x == a.x + c.x && b.y + d.y == a.y + c.y && b != d;
    (square && least.x < most.x && least.y < most.y).then_some((least, most))
}

/// A shape to join the cells of: the bits of its corners, and whether it only stops from above.
type Shaped = (Vec<(u32, u32)>, bool);

/// What a solid layer blocks. Boxes that go on in the next tile are one, so that bodies sliding
/// over a floor meet no seams.
pub fn solids(tree: &SceneTree, h: Handle<Node>) -> Vec<Solid> {
    let (size, origin) = (crate::tile_size(tree, h), crate::origin(tree, h));
    let rules = Rules::of(tree, h);
    let plain = Rule::default();
    // The cells of each shape that blocks, so that those of one can be joined.
    let mut groups: BTreeMap<Shaped, (Vec<Vec2>, Cells)> = BTreeMap::new();
    for (cell, tile) in crate::cells(tree, h) {
        let rule = rules.get(tile).unwrap_or(&plain);
        let Some(outline) = rule.outline(tile.0 & !COLUMN) else {
            continue;
        };
        let bits = outline.iter().map(|p| (p.x.to_bits(), p.y.to_bits()));
        let key = (bits.collect(), rule.one_way);
        let group = groups.entry(key).or_insert((outline, Cells::new()));
        group.1.insert(cell, tile);
    }
    let mut out = Vec::new();
    for ((_, one_way), (outline, cells)) in groups {
        let mut add = |shape: Shape, at: Vec2| {
            let mut piece = Piece::from(shape);
            piece.one_way = one_way.then_some(OneWay {
                direction: Vec2::new(0.0, 1.0),
                margin: 1.0,
            });
            if piece.valid() {
                out.push((piece, origin + at));
            }
        };
        let corner = |x: i32, y: i32| Vec2::new(x as f32 * size.x, y as f32 * size.y);
        if let Some((least, most)) = boxed(&outline) {
            let across = least.x <= 0.0 && most.x >= 1.0;
            // What only stops from above has a top in every row.
            let down = least.y <= 0.0 && most.y >= 1.0 && !one_way;
            for b in crate::joined(&cells, across, down) {
                let (w, h) = (b.w as f32 - 1.0, b.h as f32 - 1.0);
                let from = Vec2::new(least.x * size.x, least.y * size.y);
                let to = Vec2::new((most.x + w) * size.x, (most.y + h) * size.y);
                let half = (to - from) * 0.5;
                add(Shape::Box { half }, corner(b.x, b.y) + from + half);
            }
            continue;
        }
        let middle = Vec2::new(size.x * 0.5, size.y * 0.5);
        let scaled: Vec<Vec2> = outline
            .iter()
            .map(|p| Vec2::new(p.x * size.x, p.y * size.y) - middle)
            .collect();
        let hulls = hulls(&scaled);
        for (x, y) in cells.keys() {
            for hull in &hulls {
                add(Shape::Polygon(*hull), corner(*x, *y) + middle);
            }
        }
    }
    out
}

/// Whether some layer has tiles that go through frames.
pub fn any_moves(tree: &SceneTree) -> bool {
    let layer = |h: &Handle<Node>| tree.node(*h).is_some_and(|n| crate::is_layer(n.kind()));
    let all = tree.subtree(tree.root());
    all.into_iter()
        .any(|h| layer(&h) && tree.property(h, RULES).is_some() && Rules::of(tree, h).moves())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(cells: &Cells, rules: &Rules) -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let h = t.add_child(t.root(), "Map", "TileMapLayer").unwrap();
        t.set_property(h, crate::CELLS, crate::encode(cells))
            .unwrap();
        if let Some(rules) = rules.encode() {
            t.set_property(h, RULES, rules).unwrap();
        }
        (t, h)
    }

    fn ramp() -> Blocks {
        Blocks::Inside(vec![
            Vec2::new(0.0, 1.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
        ])
    }

    #[test]
    fn rules_read_back_and_plain_ones_are_forgotten() {
        let mut rules = Rules::default();
        rules.change((3, 1), |r| {
            r.blocks = ramp();
            r.one_way = true;
            r.frames = 4;
            r.rate = 12.0;
            r.name = "lava".into();
            r.land = 2;
            r.joins = 0b101;
        });
        rules.change((0, 0), |r| r.blocks = Blocks::Nothing);
        let (t, h) = layer(&Cells::new(), &rules);
        assert_eq!(Rules::of(&t, h), rules);
        rules.change((3, 1), |r| *r = Rule::default());
        rules.change((0, 0), |r| r.blocks = Blocks::Whole);
        assert_eq!(rules.encode(), None);
    }

    #[test]
    fn senseless_rules_are_plain_ones() {
        let junk = |v: Variant| Rule::read(&v);
        assert_eq!(junk(Variant::Int(3)), Rule::default());
        let d = |k: &str, v: Variant| Variant::Dict(BTreeMap::from([(k.to_string(), v)]));
        let nan = Variant::Float(f64::NAN);
        assert_eq!(junk(d("rate", nan.clone())), Rule::default());
        assert_eq!(junk(d("frames", Variant::Int(-4))).frames, 1);
        assert_eq!(junk(d("frames", Variant::Int(i64::MAX))).frames, MAX_FRAMES);
        assert_eq!(junk(d("land", Variant::Int(99))).land, LANDS);
        let points = Variant::Array(vec![nan; 8]);
        assert_eq!(junk(d("blocks", points)).blocks, Blocks::Whole);
    }

    #[test]
    fn plain_tiles_still_block_as_joined_boxes() {
        let floor: Cells = (0..10).map(|x| ((x, 0), (0, 0))).collect();
        let (t, h) = layer(&floor, &Rules::default());
        let all = solids(&t, h);
        assert_eq!(all.len(), 1);
        let half = Vec2::new(80.0, 8.0);
        let (piece, at) = all.first().unwrap();
        assert_eq!((piece.shape, *at), (Shape::Box { half }, half));
    }

    #[test]
    fn each_tile_blocks_with_its_own_shape() {
        let mut rules = Rules::default();
        rules.change((1, 0), |r| r.blocks = ramp());
        rules.change((2, 0), |r| r.blocks = Blocks::Nothing);
        // The lower half of a tile, that one can jump up through.
        rules.change((3, 0), |r| {
            r.blocks = Blocks::Inside(
                [(0.0, 0.5), (1.0, 0.5), (1.0, 1.0), (0.0, 1.0)]
                    .map(|(x, y)| Vec2::new(x, y))
                    .to_vec(),
            );
            r.one_way = true;
        });
        let map = Cells::from([
            ((0, 0), (1, 0)),
            ((1, 0), (1 | FLIP_H, 0)),
            ((2, 0), (2, 0)),
            ((4, 0), (3, 0)),
            ((5, 0), (3, 0)),
            ((5, 1), (3, 0)),
        ]);
        let (t, h) = layer(&map, &rules);
        let all = solids(&t, h);
        let ramps: Vec<_> = all
            .iter()
            .filter_map(|(p, at)| match &p.shape {
                Shape::Polygon(hull) => Some((hull.corners().to_vec(), *at)),
                _ => None,
            })
            .collect();
        assert_eq!(ramps.len(), 2);
        // The mirrored one goes down to the right: its corner is above on the left.
        let up = |at: f32, x: f32| {
            let (corners, _) = ramps.iter().find(|(_, p)| p.x == at).unwrap();
            corners.contains(&Vec2::new(x, -8.0))
        };
        assert!(up(8.0, 8.0) && !up(8.0, -8.0));
        assert!(up(24.0, -8.0) && !up(24.0, 8.0));
        let ledges: Vec<_> = all.iter().filter(|(p, _)| p.one_way.is_some()).collect();
        // Two rows of ledges, the upper one in a single piece.
        assert_eq!(ledges.len(), 2);
        let (upper, at) = ledges.iter().find(|(_, at)| at.y < 16.0).unwrap();
        let half = Vec2::new(16.0, 4.0);
        assert_eq!(
            (upper.shape, *at),
            (Shape::Box { half }, Vec2::new(80.0, 12.0))
        );
        assert_eq!(all.len(), 4);
    }

    #[test]
    fn a_tile_goes_through_its_frames() {
        let mut rules = Rules::default();
        rules.change((5, 2), |r| (r.frames, r.rate) = (3, 10.0));
        let at = |time| rules.column((5 | FLIP_V, 2), time);
        assert_eq!([0.0, 0.15, 0.25, 0.35].map(at), [5, 6, 7, 5]);
        assert_eq!([f32::NAN, -1.0].map(at), [5, 5]);
        assert_eq!(rules.column((4, 2), 9.0), 4);
    }

    #[test]
    fn a_land_puts_its_own_edges() {
        let mut rules = Rules::default();
        rules.block((0, 0), 1);
        let mut map = Cells::new();
        let square: Vec<(i32, i32)> = (0..4).flat_map(|y| (0..4).map(move |x| (x, y))).collect();
        rules.lay(&mut map, 1, &square, 100);
        let tile = |map: &Cells, x, y| map.get(&(x, y)).copied();
        assert_eq!(tile(&map, 0, 0), Some((0, 0)));
        assert_eq!(tile(&map, 2, 0), Some((1, 0)));
        assert_eq!(tile(&map, 3, 3), Some((2, 2)));
        assert_eq!(tile(&map, 1, 2), Some((1, 1)));
        // With its top row gone, the next one is the edge.
        for x in 0..4 {
            map.remove(&(x, 0));
        }
        rules.settle(&mut map, &[(0, 0), (1, 0), (2, 0), (3, 0)]);
        assert_eq!(tile(&map, 0, 1), Some((0, 0)));
        assert_eq!(tile(&map, 1, 1), Some((1, 0)));
        // A sheet without that land changes nothing.
        let before = map.clone();
        rules.lay(&mut map, 7, &square, 100);
        assert_eq!(map, before);
    }

    #[test]
    fn lands_do_not_grow_past_what_a_layer_holds() {
        let mut rules = Rules::default();
        rules.block((0, 0), 1);
        let mut map = Cells::new();
        let row: Vec<(i32, i32)> = (0..9).map(|x| (x, 0)).collect();
        rules.lay(&mut map, 1, &row, 4);
        assert_eq!(map.len(), 4);
        rules.settle(&mut map, &[(i32::MAX, i32::MIN)]);
    }

    #[test]
    fn several_tiles_for_one_place_take_turns() {
        let mut rules = Rules::default();
        for x in 0..4 {
            rules.change((x, 0), |r| (r.land, r.joins) = (1, 0xFF));
        }
        let mut map = Cells::new();
        let cells: Vec<(i32, i32)> = (0..12).flat_map(|y| (0..12).map(move |x| (x, y))).collect();
        rules.lay(&mut map, 1, &cells, 1000);
        let used: BTreeSet<_> = map.values().collect();
        assert!(used.len() > 1, "{used:?}");
        // Painting over them again leaves them as they are.
        let before = map.clone();
        rules.lay(&mut map, 1, &cells, 1000);
        assert_eq!(map, before);
    }
}
