// SPDX-License-Identifier: MIT
//! Shapes that never move, laid out so that thousands of small things can ask what is in their way.

use crate::collide::gap;
use crate::query::meets;
use crate::shape::{Piece, Placed, Shape};
use orbe_math::Vec2;
use std::collections::HashMap;

/// Side of the squares the shapes are sorted into.
const CELL: f32 = 128.0;
/// A shape over more squares than this is looked at from everywhere.
const MOST_CELLS: f32 = 1024.0;
/// Most shapes that are kept.
const MOST: usize = 16_384;

/// What a small ball met on its way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bump {
    /// Where its middle was when they touched, or where it is out of what it was in.
    pub at: Vec2,
    /// How much of the way was free, from 0 to 1.
    pub fraction: f32,
    /// Unit vector out of what it met.
    pub normal: Vec2,
}

/// Shapes that stay where they are.
#[derive(Clone, Debug, Default)]
pub struct Still {
    shapes: Vec<(Placed, Vec2, Vec2)>,
    cells: HashMap<(i32, i32), Vec<u32>>,
    /// Those too large for squares.
    everywhere: Vec<u32>,
}

/// The squares between two corners, first and last of each way.
fn squares(low: Vec2, high: Vec2) -> [i32; 4] {
    [low.x, low.y, high.x, high.y].map(|v| (v / CELL).floor() as i32)
}

impl Still {
    /// These shapes, or the first of too many.
    pub fn new(shapes: impl IntoIterator<Item = Placed>) -> Still {
        let mut still = Still::default();
        for (shape, i) in shapes.into_iter().take(MOST).zip(0_u32..) {
            let (low, high) = shape.bounds();
            if !(low.is_finite() && high.is_finite()) {
                still.shapes.push((shape, Vec2::ZERO, Vec2::ZERO));
                continue;
            }
            still.shapes.push((shape, low, high));
            let over = (high - low) * (1.0 / CELL);
            let far = low.length().max(high.length()) > 1.0e8;
            if far || (over.x + 1.0) * (over.y + 1.0) > MOST_CELLS {
                still.everywhere.push(i);
                continue;
            }
            let [left, top, right, bottom] = squares(low, high);
            for x in left..=right {
                for y in top..=bottom {
                    still.cells.entry((x, y)).or_default().push(i);
                }
            }
        }
        still
    }

    /// Whether there is nothing.
    pub fn is_empty(&self) -> bool {
        self.shapes.is_empty()
    }

    /// The first thing a ball of `radius` meets on its way from `from` to `to`, or what it is
    /// already in. One that leaves what it touches meets nothing.
    pub fn bump(&self, from: Vec2, to: Vec2, radius: f32) -> Option<Bump> {
        let ball = Piece::from(Shape::Circle { radius });
        let (ball, way) = (Placed::new(&ball, from, 0.0), to - from);
        let edge = Vec2::new(radius, radius);
        let low = Vec2::new(from.x.min(to.x), from.y.min(to.y)) - edge;
        let high = Vec2::new(from.x.max(to.x), from.y.max(to.y)) + edge;
        if !(low.is_finite() && high.is_finite()) || low.length().max(high.length()) > 1.0e8 {
            return None;
        }
        let mut first: Option<Bump> = None;
        let mut look = |i: &u32| {
            let Some((shape, least, most)) = self.shapes.get(*i as usize) else {
                return;
            };
            let apart = least.x > high.x || most.x < low.x || least.y > high.y || most.y < low.y;
            if apart {
                return;
            }
            let Some(met) = meet(&ball, from, way, shape) else {
                return;
            };
            if first.is_none_or(|b| met.fraction < b.fraction) {
                first = Some(met);
            }
        };
        self.everywhere.iter().for_each(&mut look);
        let [left, top, right, bottom] = squares(low, high);
        // One going so fast is not stopped by what it passes far from either end.
        for x in left..=right.min(left.saturating_add(64)) {
            for y in top..=bottom.min(top.saturating_add(64)) {
                self.cells
                    .get(&(x, y))
                    .into_iter()
                    .flatten()
                    .for_each(&mut look);
            }
        }
        first
    }
}

fn meet(ball: &Placed, from: Vec2, way: Vec2, shape: &Placed) -> Option<Bump> {
    let inside = gap(ball, shape).filter(|g| g.distance < 0.0 && shape.one_way.is_none());
    if let Some(g) = inside {
        // Out by the shortest way.
        return Some(Bump {
            at: from + g.normal * g.distance,
            fraction: 0.0,
            normal: -g.normal,
        });
    }
    let (fraction, g) = meets(ball, way, shape, 0.0)?;
    Some(Bump {
        at: from + way * fraction,
        fraction,
        normal: -g.normal,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::OneWay;

    fn v(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }

    fn plank(at: Vec2, half: Vec2) -> Placed {
        Placed::new(&Piece::from(Shape::Box { half }), at, 0.0)
    }

    #[test]
    fn a_ball_meets_the_first_thing_in_its_way() {
        let still = Still::new([
            plank(v(0.0, 100.0), v(50.0, 1.0)),
            plank(v(0.0, 60.0), v(50.0, 1.0)),
            plank(v(900.0, 0.0), v(50.0, 1.0)),
        ]);
        // Far faster than the planks are thick.
        let b = still.bump(v(3.0, 0.0), v(3.0, 500.0), 4.0).unwrap();
        assert!((b.at.y - 55.0).abs() < 0.01 && b.at.x == 3.0, "{b:?}");
        assert!((b.normal - v(0.0, -1.0)).length() < 1e-4);
        assert!((b.fraction - 0.11).abs() < 1e-3);
        assert_eq!(still.bump(v(200.0, 0.0), v(200.0, 500.0), 4.0), None);
        // From what it touches it goes away freely.
        assert_eq!(still.bump(b.at, v(3.0, 0.0), 4.0), None);
        // One inside is taken out by the nearest side.
        let b = still.bump(v(0.0, 59.8), v(0.0, 59.9), 4.0).unwrap();
        assert!(
            b.fraction == 0.0 && (b.at.y - 55.0).abs() < 0.01 && b.normal.y < -0.99,
            "{b:?}"
        );
    }

    #[test]
    fn a_ledge_stops_only_what_falls_on_it() {
        let mut ledge = Piece::from(Shape::Box { half: v(50.0, 2.0) });
        ledge.one_way = Some(OneWay {
            direction: v(0.0, 1.0),
            margin: 1.0,
        });
        let still = Still::new([Placed::new(&ledge, Vec2::ZERO, 0.0)]);
        assert_eq!(still.bump(v(0.0, 20.0), v(0.0, -20.0), 1.0), None);
        assert!(still.bump(v(0.0, -20.0), v(0.0, 20.0), 1.0).is_some());
    }

    #[test]
    fn a_floor_without_end_is_met_far_away_and_nonsense_is_not() {
        let still = Still::new([plank(v(0.0, 1.0e6), v(1.0e7, 1.0e6))]);
        assert!(still.bump(v(9.0e6, -5.0), v(9.0e6, 5.0), 1.0).is_some());
        for bad in [f32::NAN, f32::INFINITY, 1.0e30] {
            assert_eq!(still.bump(v(bad, 0.0), v(0.0, bad), 1.0), None);
            assert_eq!(still.bump(v(0.0, -5.0), v(0.0, -4.0), bad), None);
        }
        assert!(Still::new([]).is_empty());
    }
}
