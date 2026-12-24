// SPDX-License-Identifier: MIT
//! Smooth curves through a list of points (centripetal enough for drawing and following: the
//! uniform Catmull-Rom spline, which passes through every point it is given).

use crate::{Vec2, Vec3};

/// Straight pieces each stretch between two points is cut into.
const PIECES: u8 = 16;
/// Most points a curve is given; a longer list is left as it is.
const MOST: usize = 10_000;

/// The curve through `points`, as the run of points of its straight pieces. A `closed` curve goes
/// on from the last point to the first; the first is not repeated at the end. Fewer than three
/// points, or too many, come back as they are.
pub fn smooth3(points: &[Vec3], closed: bool) -> Vec<Vec3> {
    let count = points.len();
    if count < 3 || count > MOST / usize::from(PIECES) {
        return points.to_vec();
    }
    let at = |i: usize, step: isize| -> Vec3 {
        let j = i as isize + step;
        let j = if closed {
            j.rem_euclid(count as isize)
        } else {
            j.clamp(0, count as isize - 1)
        };
        points.get(j as usize).copied().unwrap_or(Vec3::ZERO)
    };
    let stretches = if closed { count } else { count - 1 };
    let mut out = Vec::with_capacity(stretches * usize::from(PIECES) + 1);
    for i in 0..stretches {
        let (before, from, to, after) = (at(i, -1), at(i, 0), at(i, 1), at(i, 2));
        for piece in 0..PIECES {
            let t = f32::from(piece) / f32::from(PIECES);
            let (t2, t3) = (t * t, t * t * t);
            out.push(
                (from * 2.0
                    + (to - before) * t
                    + (before * 2.0 - from * 5.0 + to * 4.0 - after) * t2
                    + (from * 3.0 - before - to * 3.0 + after) * t3)
                    * 0.5,
            );
        }
    }
    if !closed {
        out.extend(points.last().copied());
    }
    out
}

/// [`smooth3`] for points on a plane.
pub fn smooth2(points: &[Vec2], closed: bool) -> Vec<Vec2> {
    let deep: Vec<Vec3> = points.iter().map(|p| Vec3::new(p.x, p.y, 0.0)).collect();
    smooth3(&deep, closed)
        .into_iter()
        .map(|p| Vec2::new(p.x, p.y))
        .collect()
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
        let open = smooth2(&corners, false);
        assert_eq!(open.len(), 2 * 16 + 1);
        assert_eq!(open.first(), Some(&corners[0]));
        assert_eq!(open.get(16), Some(&corners[1]));
        assert_eq!(open.last(), Some(&corners[2]));
        // It overshoots the straight line before the corner.
        assert!(open.get(8).is_some_and(|p| p.y < -0.5));
        let loop_ = smooth2(&corners, true);
        assert_eq!(loop_.len(), 3 * 16);
        // Two points, or too many, stay as they are.
        assert_eq!(smooth2(&corners[..2], false), corners[..2].to_vec());
        let many = vec![Vec2::ZERO; 1000];
        assert_eq!(smooth2(&many, false).len(), 1000);
    }
}
