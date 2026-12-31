// SPDX-License-Identifier: MIT
//! A factor over a life from 0 to 1, such as `scale_amount_curve`: a list of points, each either a
//! place, `vec2(age, factor)`, joined to the next by a straight line, or a place with how steep the
//! curve is as it comes in and as it goes out, `[vec2(age, factor), in, out]`. A side that is `nil`
//! goes straight to its neighbour.

use crate::Variant;
use orbe_math::Vec2;

/// Most points that are read.
const MAX_KNOTS: usize = 256;
/// The steepest a curve goes, and the highest.
const MOST: f32 = 1000.0;

/// A point of a [`Curve`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knot {
    /// Its age and its factor.
    pub at: Vec2,
    /// How steep the curve is as it comes in; `None` when it comes straight.
    pub into: Option<f32>,
    /// How steep the curve is as it goes out; `None` when it goes straight.
    pub out: Option<f32>,
}

impl Knot {
    /// A corner between straight lines.
    pub fn corner(at: Vec2) -> Knot {
        Knot {
            at,
            into: None,
            out: None,
        }
    }

    fn read(v: &Variant) -> Option<Knot> {
        let place = |v: &Variant| match v {
            Variant::Vec2(p) if p.is_finite() => Some(*p),
            _ => None,
        };
        let steep = |v: Option<&Variant>| {
            let slope = match v? {
                Variant::Float(f) => *f as f32,
                Variant::Int(i) => *i as f32,
                _ => return None,
            };
            slope.is_finite().then(|| slope.clamp(-MOST, MOST))
        };
        match v {
            Variant::Array(parts) => Some(Knot {
                at: place(parts.first()?)?,
                into: steep(parts.get(1)),
                out: steep(parts.get(2)),
            }),
            v => place(v).map(Knot::corner),
        }
    }

    fn write(&self) -> Variant {
        if (self.into, self.out) == (None, None) {
            return Variant::Vec2(self.at);
        }
        let steep = |s: Option<f32>| s.map_or(Variant::Nil, |s| Variant::Float(f64::from(s)));
        Variant::Array(vec![
            Variant::Vec2(self.at),
            steep(self.into),
            steep(self.out),
        ])
    }
}

/// A factor over a life.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Curve(Vec<Knot>);

impl Curve {
    /// The curve a property holds; empty when it holds none.
    pub fn read(value: Option<&Variant>) -> Curve {
        match value {
            Some(Variant::Array(all)) => Curve::from_items(all),
            _ => Curve::default(),
        }
    }

    /// The curve through the points of a list; what is not one is left out.
    pub fn from_items(items: &[Variant]) -> Curve {
        Curve::new(items.iter().filter_map(Knot::read).collect())
    }

    /// The curve through `knots`, put in order of age.
    pub fn new(mut knots: Vec<Knot>) -> Curve {
        knots.truncate(MAX_KNOTS);
        knots.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
        Curve(knots)
    }

    /// The value of a property that holds this curve.
    pub fn write(&self) -> Variant {
        Variant::Array(self.0.iter().map(Knot::write).collect())
    }

    /// Its points, in order of age.
    pub fn knots(&self) -> &[Knot] {
        &self.0
    }

    /// Whether it has no points, and so changes nothing.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The factor at `t`, 1 when there is no curve.
    pub fn at(&self, t: f32) -> f32 {
        let after = self.0.partition_point(|k| k.at.x <= t);
        match (
            after.checked_sub(1).and_then(|i| self.0.get(i)),
            self.0.get(after),
        ) {
            (Some(a), Some(b)) => between(a, b, t),
            (Some(only), None) | (None, Some(only)) => only.at.y,
            (None, None) => 1.0,
        }
        .clamp(-MOST, MOST)
    }

    /// The mean of the factor from birth to `t`.
    pub fn mean(&self, t: f32) -> f32 {
        const PARTS: u8 = 16;
        if self.0.is_empty() {
            return 1.0;
        }
        let middle = |i: u8| (f32::from(i) + 0.5) / f32::from(PARTS) * t;
        (0..PARTS).map(|i| self.at(middle(i))).sum::<f32>() / f32::from(PARTS)
    }

    /// How steep the curve is at `t`.
    pub fn slope(&self, t: f32) -> f32 {
        const NEAR: f32 = 1e-3;
        ((self.at(t + NEAR) - self.at(t - NEAR)) / (2.0 * NEAR)).clamp(-MOST, MOST)
    }

    /// How steep the curve would be at point `i` to go through it smoothly: level at the ends and
    /// at the tops and bottoms, and else as its neighbours are placed.
    pub fn smooth(&self, i: usize) -> f32 {
        let place = |i: Option<usize>| i.and_then(|i| self.0.get(i)).map(|k| k.at);
        let around = (place(i.checked_sub(1)), place(Some(i)), place(Some(i + 1)));
        let (Some(a), Some(b), Some(c)) = around else {
            return 0.0;
        };
        if (b.y - a.y) * (c.y - b.y) <= 0.0 || c.x <= a.x {
            return 0.0;
        }
        ((c.y - a.y) / (c.x - a.x)).clamp(-MOST, MOST)
    }
}

/// The factor at `t`, between `a` and `b`.
fn between(a: &Knot, b: &Knot, t: f32) -> f32 {
    let (long, high) = (b.at.x - a.at.x, b.at.y - a.at.y);
    if long <= 0.0 {
        return b.at.y;
    }
    let u = (t - a.at.x) / long;
    if (a.out, b.into) == (None, None) {
        return a.at.y + high * u;
    }
    // How much it would climb in the whole stretch, going out and coming in.
    let (out, into) = (
        a.out.map_or(high, |s| s * long),
        b.into.map_or(high, |s| s * long),
    );
    let v = 1.0 - u;
    a.at.y + high * u * u * (3.0 - 2.0 * u) + out * u * v * v - into * u * u * v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn knot(x: f32, y: f32, into: Option<f32>, out: Option<f32>) -> Knot {
        let at = Vec2::new(x, y);
        Knot { at, into, out }
    }

    #[test]
    fn straight_and_bent_stretches_meet_at_their_points() {
        let c = Curve::new(vec![
            knot(1.0, 0.0, None, None),
            knot(0.0, 1.0, None, Some(0.0)),
            knot(0.5, 3.0, Some(0.0), None),
        ]);
        assert_eq!([c.at(0.0), c.at(0.5), c.at(1.0)], [1.0, 3.0, 0.0]);
        // Level at both ends, it is halfway up in the middle, and barely off its start.
        assert!((c.at(0.25) - 2.0).abs() < 1e-6);
        assert!((c.at(0.05) - 1.056).abs() < 1e-3, "{}", c.at(0.05));
        assert!((c.at(0.75) - 1.5).abs() < 1e-6, "the rest is straight");
        assert_eq!([c.at(-1.0), c.at(9.0)], [1.0, 0.0]);
        assert_eq!(Curve::default().at(0.3), 1.0);
        // The slopes are what the curve has: a tenth of the way out, and back from the end.
        let c = Curve::new(vec![
            knot(0.0, 0.0, None, Some(4.0)),
            knot(2.0, 1.0, Some(-3.0), None),
        ]);
        assert!((c.slope(1.0) - 0.5).abs() < 0.01, "{}", c.slope(1.0));
        assert!((c.at(1e-3) / 1e-3 - 4.0).abs() < 0.05);
        assert!(((1.0 - c.at(2.0 - 1e-3)) / 1e-3 + 3.0).abs() < 0.05);
    }

    #[test]
    fn a_curve_is_kept_as_it_was_written() {
        let c = Curve::new(vec![
            knot(0.0, 1.0, None, None),
            knot(0.5, 2.0, Some(1.5), None),
            knot(1.0, 0.0, Some(-0.5), Some(0.25)),
        ]);
        let value = c.write();
        assert_eq!(Curve::read(Some(&value)), c);
        let Variant::Array(all) = value else { panic!() };
        assert_eq!(all[0], Variant::Vec2(Vec2::new(0.0, 1.0)));
        // What is not a point is left out, and steepness has a limit.
        let odd = Variant::Array(vec![
            Variant::Int(3),
            Variant::Array(vec![]),
            Variant::Vec2(Vec2::new(f32::NAN, 0.0)),
            Variant::Array(vec![
                Variant::Vec2(Vec2::ZERO),
                Variant::Float(f64::INFINITY),
                Variant::Float(1e9),
            ]),
        ]);
        let odd = Curve::read(Some(&odd));
        assert_eq!(odd.knots(), [knot(0.0, 0.0, None, Some(1000.0))]);
        assert!(Curve::read(Some(&Variant::Int(1))).is_empty());
    }

    #[test]
    fn a_smooth_point_is_level_at_a_top_and_leans_on_a_slope() {
        let at = |x, y| Knot::corner(Vec2::new(x, y));
        let c = Curve::new(vec![at(0.0, 0.0), at(0.5, 1.0), at(1.0, 2.0)]);
        assert_eq!([c.smooth(0), c.smooth(1), c.smooth(2)], [0.0, 2.0, 0.0]);
        let c = Curve::new(vec![at(0.0, 0.0), at(0.5, 1.0), at(1.0, 0.5)]);
        assert_eq!([c.smooth(1), c.smooth(9)], [0.0, 0.0]);
        // Two at one place are a step.
        let c = Curve::new(vec![at(0.0, 0.0), at(0.5, 0.0), at(0.5, 1.0)]);
        assert_eq!([c.at(0.49), c.at(0.5), c.smooth(1)], [0.0, 1.0, 0.0]);
    }
}
