// SPDX-License-Identifier: MIT
use crate::Vec3;
use core::ops::Mul;

/// A rotation quaternion (`x`, `y`, `z` imaginary, `w` real).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    /// Imaginary i.
    pub x: f32,
    /// Imaginary j.
    pub y: f32,
    /// Imaginary k.
    pub z: f32,
    /// Real part.
    pub w: f32,
}

impl Default for Quat {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Quat {
    /// The identity rotation.
    pub const IDENTITY: Quat = Quat {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 1.0,
    };

    /// Rotation of `angle` radians around `axis`, or `None` when the axis is zero or non-finite.
    pub fn from_axis_angle(axis: Vec3, angle: f32) -> Option<Quat> {
        let a = axis.normalized()?;
        let (s, c) = (angle * 0.5).sin_cos();
        Some(Quat {
            x: a.x * s,
            y: a.y * s,
            z: a.z * s,
            w: c,
        })
    }

    /// The rotation that turns the x and y axes to `x` and `y`. They need not be of length one, nor
    /// quite at right angles: `y` only says which way round the turn is. `None` when they point the
    /// same way or a number is not finite.
    pub fn from_axes(x: Vec3, y: Vec3) -> Option<Quat> {
        let x = x.normalized()?;
        let y = y.normalized()?;
        let y = (y - x * x.dot(y))
            .normalized()
            .filter(|_| x.cross(y).length() > 1e-6)?;
        let z = x.cross(y);
        // The largest part is found from the diagonal and the others from it, which stays exact.
        let trace = x.x + y.y + z.z;
        let q = if trace > 0.0 {
            Quat {
                x: y.z - z.y,
                y: z.x - x.z,
                z: x.y - y.x,
                w: 1.0 + trace,
            }
        } else if x.x >= y.y && x.x >= z.z {
            Quat {
                x: 1.0 + x.x - y.y - z.z,
                y: x.y + y.x,
                z: x.z + z.x,
                w: y.z - z.y,
            }
        } else if y.y >= z.z {
            Quat {
                x: x.y + y.x,
                y: 1.0 + y.y - x.x - z.z,
                z: y.z + z.y,
                w: z.x - x.z,
            }
        } else {
            Quat {
                x: x.z + z.x,
                y: y.z + z.y,
                z: 1.0 + z.z - x.x - y.y,
                w: x.y - y.x,
            }
        };
        q.normalized()
    }

    /// The rotation of these angles in radians: around z first, then x, then y. `None` when one is
    /// not finite.
    pub fn from_euler(angles: Vec3) -> Option<Quat> {
        Some(
            Quat::from_axis_angle(Vec3::Y, angles.y).filter(|_| angles.is_finite())?
                * Quat::from_axis_angle(Vec3::X, angles.x)?
                * Quat::from_axis_angle(Vec3::Z, angles.z)?,
        )
    }

    /// The angles that make this unit rotation with [`Quat::from_euler`]: x from a quarter turn
    /// back to a quarter turn forward, y and z up to half a turn either way.
    pub fn to_euler(self) -> Vec3 {
        let (x, y, z) = (
            self.rotate(Vec3::X),
            self.rotate(Vec3::Y),
            self.rotate(Vec3::Z),
        );
        let level = x.y.hypot(y.y);
        let pitch = (-z.y).atan2(level);
        if level > 1e-4 {
            Vec3::new(pitch, z.x.atan2(z.z), x.y.atan2(y.y))
        } else {
            // Straight up or down, y and z turn the same way: y does it all.
            Vec3::new(pitch, (-x.z).atan2(x.x), 0.0)
        }
    }

    /// Squared norm.
    pub fn length_squared(self) -> f32 {
        self.x * self.x + self.y * self.y + self.z * self.z + self.w * self.w
    }

    /// The unit quaternion, or `None` for a zero or non-finite one.
    pub fn normalized(self) -> Option<Quat> {
        let len = self.length_squared().sqrt();
        if len > 0.0 && len.is_finite() {
            Some(Quat {
                x: self.x / len,
                y: self.y / len,
                z: self.z / len,
                w: self.w / len,
            })
        } else {
            None
        }
    }

    /// The unit quaternion a fraction `t` of the shortest way from `self` to `to`, both unit.
    pub fn slerp(self, to: Quat, t: f32) -> Quat {
        let mut dot = self.x * to.x + self.y * to.y + self.z * to.z + self.w * to.w;
        let sign = if dot < 0.0 { -1.0 } else { 1.0 };
        dot *= sign;
        // Nearly the same direction: the straight line is as good and does not divide by zero.
        let (a, b) = if dot > 0.9995 {
            (1.0 - t, t)
        } else {
            let angle = dot.acos();
            let inverse = angle.sin().recip();
            (
                ((1.0 - t) * angle).sin() * inverse,
                (t * angle).sin() * inverse,
            )
        };
        let b = b * sign;
        Quat {
            x: self.x * a + to.x * b,
            y: self.y * a + to.y * b,
            z: self.z * a + to.z * b,
            w: self.w * a + to.w * b,
        }
        .normalized()
        .unwrap_or(self)
    }

    /// The conjugate (the inverse for a unit quaternion).
    pub fn conjugate(self) -> Quat {
        Quat {
            x: -self.x,
            y: -self.y,
            z: -self.z,
            w: self.w,
        }
    }

    /// Rotates a vector.
    pub fn rotate(self, v: Vec3) -> Vec3 {
        let q = Vec3::new(self.x, self.y, self.z);
        let t = q.cross(v) * 2.0;
        v + t * self.w + q.cross(t)
    }
}

impl Mul for Quat {
    type Output = Quat;
    /// Hamilton product: `(a * b).rotate(v) == a.rotate(b.rotate(v))`.
    fn mul(self, o: Quat) -> Quat {
        Quat {
            x: self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            y: self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            z: self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
            w: self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approx_eq;
    use core::f32::consts::FRAC_PI_2;

    #[test]
    fn slerp_goes_the_shortest_way_at_a_steady_pace() {
        let end = Quat::from_axis_angle(Vec3::Y, FRAC_PI_2).unwrap();
        let third = Quat::from_axis_angle(Vec3::Y, FRAC_PI_2 / 3.0).unwrap();
        for to in [
            end,
            Quat {
                x: -end.x,
                y: -end.y,
                z: -end.z,
                w: -end.w,
            },
        ] {
            let at = Quat::IDENTITY.slerp(to, 1.0 / 3.0);
            assert!(approx_eq(at.y.abs(), third.y) && approx_eq(at.w.abs(), third.w));
        }
    }

    #[test]
    fn quarter_turn_about_y() {
        let q = Quat::from_axis_angle(Vec3::Y, FRAC_PI_2).unwrap();
        let v = q.rotate(Vec3::X);
        assert!(v.x.abs() < 1e-5 && v.y.abs() < 1e-5 && approx_eq(v.z, -1.0));
    }

    #[test]
    fn zero_axis_is_none() {
        assert!(Quat::from_axis_angle(Vec3::ZERO, 1.0).is_none());
    }

    fn same(a: Quat, b: Quat) -> bool {
        [Vec3::X, Vec3::Y, Vec3::Z]
            .iter()
            .all(|v| (a.rotate(*v) - b.rotate(*v)).length() < 2e-3)
    }

    #[test]
    fn angles_and_axes_give_the_same_turn_back() {
        for i in -8..=8 {
            for j in -8..=8 {
                for k in -8..=8 {
                    let step = core::f32::consts::FRAC_PI_4 * 0.5;
                    let angles = Vec3::new(i as f32, j as f32, k as f32) * step;
                    let q = Quat::from_euler(angles).unwrap();
                    assert!(
                        same(q, Quat::from_euler(q.to_euler()).unwrap()),
                        "{angles:?}"
                    );
                    let (x, y) = (q.rotate(Vec3::X), q.rotate(Vec3::Y));
                    let axes = Quat::from_axes(x * 3.0, y * 0.5 + x).unwrap();
                    assert!(same(q, axes), "{angles:?}");
                }
            }
        }
        // z first, then x, then y.
        let q = Quat::from_euler(Vec3::new(FRAC_PI_2, 0.0, FRAC_PI_2)).unwrap();
        assert!((q.rotate(Vec3::X) - Vec3::Z).length() < 1e-5);
    }

    #[test]
    fn angles_and_axes_that_are_no_turn_are_none() {
        assert!(Quat::from_axes(Vec3::X, Vec3::X * 2.0).is_none());
        assert!(Quat::from_axes(Vec3::ZERO, Vec3::Y).is_none());
        assert!(Quat::from_axes(Vec3::X, Vec3::new(f32::NAN, 1.0, 0.0)).is_none());
        assert!(Quat::from_euler(Vec3::new(0.0, f32::INFINITY, 0.0)).is_none());
    }

    #[test]
    fn product_composes() {
        let a = Quat::from_axis_angle(Vec3::Z, 0.4).unwrap();
        let b = Quat::from_axis_angle(Vec3::X, 0.9).unwrap();
        let v = Vec3::new(1.0, 2.0, 3.0);
        let l = (a * b).rotate(v);
        let r = a.rotate(b.rotate(v));
        assert!(approx_eq(l.x, r.x) && approx_eq(l.y, r.y) && approx_eq(l.z, r.z));
        let back = a.conjugate().rotate(a.rotate(v));
        assert!(approx_eq(back.x, v.x) && approx_eq(back.y, v.y) && approx_eq(back.z, v.z));
    }
}
