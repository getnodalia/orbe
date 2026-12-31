// SPDX-License-Identifier: MIT
//! The 3 by 3 matrices moments of inertia are.

use orbe_math::{Quat, Vec3};

/// A matrix by its rows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Mat3 {
    pub(crate) x: Vec3,
    pub(crate) y: Vec3,
    pub(crate) z: Vec3,
}

impl Mat3 {
    pub(crate) const ZERO: Mat3 = Mat3 {
        x: Vec3::ZERO,
        y: Vec3::ZERO,
        z: Vec3::ZERO,
    };

    pub(crate) fn diagonal(v: Vec3) -> Mat3 {
        Mat3 {
            x: Vec3::X * v.x,
            y: Vec3::Y * v.y,
            z: Vec3::Z * v.z,
        }
    }

    /// `a` times the transpose of `b`.
    pub(crate) fn outer(a: Vec3, b: Vec3) -> Mat3 {
        Mat3 {
            x: b * a.x,
            y: b * a.y,
            z: b * a.z,
        }
    }

    pub(crate) fn plus(self, o: Mat3) -> Mat3 {
        Mat3 {
            x: self.x + o.x,
            y: self.y + o.y,
            z: self.z + o.z,
        }
    }

    pub(crate) fn scaled(self, by: f32) -> Mat3 {
        Mat3 {
            x: self.x * by,
            y: self.y * by,
            z: self.z * by,
        }
    }

    pub(crate) fn times(self, v: Vec3) -> Vec3 {
        Vec3::new(self.x.dot(v), self.y.dot(v), self.z.dot(v))
    }

    pub(crate) fn transposed(self) -> Mat3 {
        Mat3 {
            x: Vec3::new(self.x.x, self.y.x, self.z.x),
            y: Vec3::new(self.x.y, self.y.y, self.z.y),
            z: Vec3::new(self.x.z, self.y.z, self.z.z),
        }
    }

    /// What turns a vector by this symmetric matrix and then takes `by` cross the result.
    pub(crate) fn crossed(self, by: Vec3) -> Mat3 {
        Mat3 {
            x: by.cross(self.x),
            y: by.cross(self.y),
            z: by.cross(self.z),
        }
        .transposed()
    }

    pub(crate) fn trace(self) -> f32 {
        self.x.x + self.y.y + self.z.z
    }

    /// The inverse, or `None` when there is none.
    pub(crate) fn inverse(self) -> Option<Mat3> {
        let (yz, zx, xy) = (
            self.y.cross(self.z),
            self.z.cross(self.x),
            self.x.cross(self.y),
        );
        let det = self.x.dot(yz);
        let by = 1.0 / det;
        (det != 0.0 && by.is_finite()).then(|| {
            Mat3 {
                x: yz * by,
                y: zx * by,
                z: xy * by,
            }
            .transposed()
        })
    }

    /// The same symmetric matrix for a body turned by `q`.
    pub(crate) fn turned(self, q: Quat) -> Mat3 {
        // The rows of a rotation's transpose are what it does to the axes.
        let half = Mat3 {
            x: q.rotate(self.x),
            y: q.rotate(self.y),
            z: q.rotate(self.z),
        }
        .transposed();
        Mat3 {
            x: q.rotate(half.x),
            y: q.rotate(half.y),
            z: q.rotate(half.z),
        }
    }

    /// Moves a moment of inertia for one unit of mass from the centre of mass to a point `by` away.
    pub(crate) fn shifted(self, by: Vec3) -> Mat3 {
        let far = Mat3::diagonal(Vec3::new(1.0, 1.0, 1.0) * by.length_squared());
        self.plus(far).plus(Mat3::outer(by, by).scaled(-1.0))
    }

    pub(crate) fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-4
    }

    #[test]
    fn an_inverse_undoes() {
        let m = Mat3 {
            x: Vec3::new(4.0, 1.0, 0.5),
            y: Vec3::new(1.0, 3.0, -0.2),
            z: Vec3::new(0.5, -0.2, 2.0),
        };
        let v = Vec3::new(1.0, -2.0, 3.0);
        assert!(near(m.inverse().unwrap().times(m.times(v)), v));
        assert!(Mat3::ZERO.inverse().is_none());
    }

    #[test]
    fn turning_agrees_with_turning_the_vectors() {
        let m = Mat3::diagonal(Vec3::new(1.0, 2.0, 3.0));
        let q = Quat::from_axis_angle(Vec3::new(1.0, 2.0, -0.5), 1.1).unwrap();
        let v = Vec3::new(0.3, -1.0, 2.0);
        let want = q.rotate(m.times(q.conjugate().rotate(v)));
        assert!(near(m.turned(q).times(v), want));
    }
}
