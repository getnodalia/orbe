// SPDX-License-Identifier: MIT
//! Curves through a list of points, each with two handles that shape how the curve comes in and
//! leaves (cubic Bézier stretches). A smooth curve makes the handles by itself from the points
//! beside each one, which gives the uniform Catmull-Rom spline.

use crate::{Vec2, Vec3};

/// Straight pieces each stretch between two points is cut into.
const PIECES: u8 = 16;
/// Most points a curve is given; a longer list is left as it is.
const MOST: usize = 10_000;
/// Two pieces that turn less than this (its cosine) are the same bend; more is a corner.
const BEND: f32 = 0.9;

/// The two handles of each of `points`, how far they are from it: the one the curve comes in by
/// and the one it leaves by, one pair after another. The ones `given` count; where a point has
/// none, a `smooth` curve makes them from the points beside it, and any other has a corner.
pub fn handles3(points: &[Vec3], given: &[Vec3], smooth: bool, closed: bool) -> Vec<Vec3> {
    let count = points.len();
    let at = |i: usize| points.get(i).copied().unwrap_or(Vec3::ZERO);
    let given = |i: usize| given.get(i).copied().filter(|v| v.is_finite());
    let mut out = Vec::with_capacity(count * 2);
    for i in 0..count {
        let own = [i * 2, i * 2 + 1].map(|i| given(i).unwrap_or(Vec3::ZERO));
        if smooth && count > 2 && own == [Vec3::ZERO; 2] {
            let before = match i {
                0 if closed => count - 1,
                _ => i.saturating_sub(1),
            };
            let after = match i + 1 {
                next if next < count => next,
                _ if closed => 0,
                _ => i,
            };
            let way = (at(after) - at(before)) * (1.0 / 6.0);
            out.extend([-way, way]);
        } else {
            out.extend(own);
        }
    }
    out
}

/// The curve through `points` with their `handles` (as [`handles3`] takes them), as the run of
/// points of its straight pieces. A `closed` curve goes on from the last point to the first; the
/// first is not repeated at the end. Too many points come back as they are.
pub fn curve3(points: &[Vec3], handles: &[Vec3], smooth: bool, closed: bool) -> Vec<Vec3> {
    let count = points.len();
    if count < 2 || count > MOST / usize::from(PIECES) {
        return points.to_vec();
    }
    let handles = handles3(points, handles, smooth, closed);
    let mut out = Vec::new();
    let stretches = if closed { count } else { count - 1 };
    for i in 0..stretches {
        let [from, leaving, coming, to] = stretch(points, &handles, i);
        out.push(from);
        if leaving == from && coming == to {
            continue;
        }
        for piece in 1..PIECES {
            let t = f32::from(piece) / f32::from(PIECES);
            out.push(on_curve([from, leaving, coming, to], t));
        }
    }
    if !closed {
        out.extend(points.last().copied());
    }
    out
}

/// The four places that shape the stretch after point `i`: where it starts, the two its handles
/// reach and where it ends, given the handles of every point.
pub fn stretch(points: &[Vec3], handles: &[Vec3], i: usize) -> [Vec3; 4] {
    let get = |list: &[Vec3], i: usize| list.get(i).copied().unwrap_or(Vec3::ZERO);
    let next = if i + 1 < points.len() { i + 1 } else { 0 };
    let (from, to) = (get(points, i), get(points, next));
    [
        from,
        from + get(handles, i * 2 + 1),
        to + get(handles, next * 2),
        to,
    ]
}

/// Where the curve shaped by those four places is, from `0` at its start to `1` at its end.
pub fn on_curve([from, leaving, coming, to]: [Vec3; 4], t: f32) -> Vec3 {
    let s = 1.0 - t;
    from * (s * s * s) + leaving * (3.0 * s * s * t) + coming * (3.0 * s * t * t) + to * (t * t * t)
}

/// [`curve3`] for points on a plane.
pub fn curve2(points: &[Vec2], handles: &[Vec2], smooth: bool, closed: bool) -> Vec<Vec2> {
    curve3(&deep(points), &deep(handles), smooth, closed)
        .into_iter()
        .map(|p| Vec2::new(p.x, p.y))
        .collect()
}

fn deep(points: &[Vec2]) -> Vec<Vec3> {
    points.iter().map(|p| Vec3::new(p.x, p.y, 0.0)).collect()
}

/// How long the run of straight pieces between `points` is.
pub fn length3(points: &[Vec3]) -> f64 {
    points
        .windows(2)
        .filter_map(|pair| match pair {
            [a, b] => Some(f64::from((*b - *a).length())),
            _ => None,
        })
        .sum()
}

/// The place `along` a run of straight pieces and the way it goes there. Where the pieces are
/// those of a curve the way turns little by little; at a corner it turns at once.
pub fn along3(points: &[Vec3], along: f64) -> Option<(Vec3, Vec3)> {
    let way_of = |i: usize| (*points.get(i + 1)? - *points.get(i)?).normalized();
    let mut left = along;
    let mut last = None;
    for (i, pair) in points.windows(2).enumerate() {
        let [a, b] = pair else { continue };
        let d = *b - *a;
        let length = f64::from(d.length());
        let (Some(way), true) = (way_of(i), length.is_finite()) else {
            continue;
        };
        if left <= length {
            let part = (left / length) as f32;
            // A run that ends where it starts goes on round.
            let ring = points.first() == points.last();
            let pieces = points.len() - 1;
            let beside = if part < 0.5 {
                i.checked_sub(1).or(ring.then(|| pieces - 1))
            } else {
                Some(i + 1).filter(|n| *n < pieces).or(ring.then_some(0))
            };
            let turned = beside
                .and_then(way_of)
                .filter(|other| other.dot(way) > BEND)
                .and_then(|other| way.lerp(other, (part - 0.5).abs()).normalized());
            return Some((*a + d * part, turned.unwrap_or(way)));
        }
        left -= length;
        last = Some((*b, way));
    }
    last
}

/// How far along a run of straight pieces the place nearest to `to` is.
pub fn nearest3(points: &[Vec3], to: Vec3) -> Option<f64> {
    let mut so_far = 0.0;
    let mut best: Option<(f32, f64)> = None;
    for pair in points.windows(2) {
        let [a, b] = pair else { continue };
        let d = *b - *a;
        let length = d.length();
        if length <= 0.0 || !length.is_finite() {
            continue;
        }
        let part = ((to - *a).dot(d) / (length * length)).clamp(0.0, 1.0);
        let away = (*a + d * part - to).length();
        if best.is_none_or(|(least, _)| away < least) {
            best = Some((away, so_far + f64::from(part * length)));
        }
        so_far += f64::from(length);
    }
    best.map(|(_, along)| along)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smooth_curve_goes_through_its_points_and_bends_between_them() {
        let corners = [
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(10.0, 10.0),
        ];
        let open = curve2(&corners, &[], true, false);
        assert_eq!(open.len(), 2 * 16 + 1);
        assert_eq!(open.first(), Some(&corners[0]));
        assert_eq!(open.get(16), Some(&corners[1]));
        assert_eq!(open.last(), Some(&corners[2]));
        // It overshoots the straight line before the corner.
        assert!(open.get(8).is_some_and(|p| p.y < -0.5));
        let loop_ = curve2(&corners, &[], true, true);
        assert_eq!(loop_.len(), 3 * 16);
        // Two points, or too many, stay as they are.
        assert_eq!(
            curve2(&corners[..2], &[], true, false),
            corners[..2].to_vec()
        );
        let many = vec![Vec2::ZERO; 1000];
        assert_eq!(curve2(&many, &[], true, false).len(), 1000);
    }

    #[test]
    fn handles_bend_the_stretches_beside_their_point() {
        let points = [
            Vec3::ZERO,
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::new(20.0, 0.0, 0.0),
        ];
        let up = Vec3::new(0.0, 8.0, 0.0);
        let none = Vec3::ZERO;
        let handles = [none, up, up, none, none, none];
        let run = curve3(&points, &handles, false, false);
        // The second stretch has no handles and stays a single straight piece.
        assert_eq!(run.len(), 16 + 1 + 1);
        let middle = run.get(8).copied().unwrap_or_default();
        assert!((middle - Vec3::new(5.0, 6.0, 0.0)).length() < 1e-4);
        // A smooth curve only makes the handles that are not there.
        let made = handles3(&points, &handles, true, false);
        assert_eq!(made.get(1..3), Some([up, up].as_slice()));
        assert!(made.get(4).is_some_and(|v| v.x < -1.0));
        // Handles that are not numbers count for nothing.
        let bad = [Vec3::new(f32::NAN, 0.0, 0.0); 6];
        assert_eq!(curve3(&points, &bad, false, false), points);
    }

    #[test]
    fn a_run_is_measured_walked_and_searched() {
        let square = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let square = square.map(|(x, y)| Vec2::new(x, y));
        let mut run = deep(&square);
        run.extend(run.first().copied());
        assert!((length3(&run) - 40.0).abs() < 1e-6);
        // A corner turns at once.
        let (at, way) = along3(&run, 9.9).unwrap();
        assert!(
            (at.x - 9.9).abs() < 1e-4 && way == Vec3::X,
            "{at:?} {way:?}"
        );
        assert_eq!(along3(&run, 10.5).unwrap().1, Vec3::Y);
        assert_eq!(along3(&run, 99.0).unwrap().0, Vec3::ZERO);
        let near = nearest3(&run, Vec3::new(14.0, 6.0, 0.0)).unwrap();
        assert!((near - 16.0).abs() < 1e-4);
        assert!(nearest3(&run[..1], Vec3::ZERO).is_none());
        // Along a curve it turns without steps.
        let mut round = curve3(&deep(&square), &[], true, true);
        round.extend(round.first().copied());
        let length = length3(&round);
        let mut before = along3(&round, 0.0).unwrap().1;
        for i in 1..=2000 {
            let now = along3(&round, length * f64::from(i) / 2000.0).unwrap().1;
            assert!(now.dot(before) > 0.9995, "{i}: {now:?} {before:?}");
            before = now;
        }
    }
}
