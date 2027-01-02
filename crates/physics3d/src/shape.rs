// SPDX-License-Identifier: MIT
//! Shapes and the pieces a body is made of.

use crate::hull::{Bulk, Hull};
use crate::matrix::Mat3;
use crate::mesh::Mesh;
use orbe_math::{Quat, Vec3};
use std::f32::consts::PI;
use std::sync::Arc;

/// Most pieces one body is made of.
pub const MAX_PIECES: usize = 1_024;
/// Largest shape dimension and position accepted.
pub(crate) const MAX_EXTENT: f32 = 1.0e6;

/// The least and the greatest corner of a box along the axes.
pub(crate) type Bounds = (Vec3, Vec3);

pub(crate) fn least(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z))
}

pub(crate) fn most(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z))
}

/// Bounds that hold nothing.
pub(crate) const NOWHERE: Bounds = (
    Vec3 {
        x: f32::INFINITY,
        y: f32::INFINITY,
        z: f32::INFINITY,
    },
    Vec3 {
        x: f32::NEG_INFINITY,
        y: f32::NEG_INFINITY,
        z: f32::NEG_INFINITY,
    },
);

pub(crate) fn around(points: impl IntoIterator<Item = Vec3>) -> Bounds {
    points
        .into_iter()
        .fold(NOWHERE, |(lo, hi), p| (least(lo, p), most(hi, p)))
}

pub(crate) fn joined(a: Bounds, b: Bounds) -> Bounds {
    (least(a.0, b.0), most(a.1, b.1))
}

/// Whether two bounds meet.
pub(crate) fn meet(a: Bounds, b: Bounds) -> bool {
    a.0.x <= b.1.x
        && b.0.x <= a.1.x
        && a.0.y <= b.1.y
        && b.0.y <= a.1.y
        && a.0.z <= b.1.z
        && b.0.z <= a.1.z
}

/// The room something takes up while it moves.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Region {
    pub(crate) bounds: Bounds,
    pub(crate) motion: Vec3,
}

impl From<Bounds> for Region {
    fn from(bounds: Bounds) -> Region {
        Region {
            bounds,
            motion: Vec3::ZERO,
        }
    }
}

impl Region {
    /// Whether it comes across a box.
    pub(crate) fn reaches(&self, (lo, hi): Bounds) -> bool {
        let axis = |from: (f32, f32), by: f32, to: (f32, f32)| {
            if by == 0.0 {
                let meets = from.0 <= to.1 && to.0 <= from.1;
                return if meets { (0.0, 1.0) } else { (1.0, 0.0) };
            }
            let (x, y) = ((to.0 - from.1) / by, (to.1 - from.0) / by);
            (x.min(y), x.max(y))
        };
        let (a, b, m) = (self.bounds.0, self.bounds.1, self.motion);
        let x = axis((a.x, b.x), m.x, (lo.x, hi.x));
        let y = axis((a.y, b.y), m.y, (lo.y, hi.y));
        let z = axis((a.z, b.z), m.z, (lo.z, hi.z));
        x.0.max(y.0).max(z.0).max(0.0) <= x.1.min(y.1).min(z.1).min(1.0)
    }
}

/// The bounds of a box after moving each point with `to`.
pub(crate) fn carried(b: Bounds, to: impl Fn(Vec3) -> Vec3) -> Bounds {
    let (xs, ys, zs) = ([b.0.x, b.1.x], [b.0.y, b.1.y], [b.0.z, b.1.z]);
    around(
        xs.into_iter()
            .flat_map(|x| ys.into_iter().map(move |y| (x, y)))
            .flat_map(|(x, y)| zs.into_iter().map(move |z| Vec3::new(x, y, z)))
            .map(to),
    )
}

/// A piece's shape, in the piece's own space.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// A ball around the origin.
    Sphere {
        /// Radius.
        radius: f32,
    },
    /// A box centred on the origin.
    Box {
        /// Half its size along each axis.
        half: Vec3,
    },
    /// Everything within `radius` of a line along the y axis.
    Capsule {
        /// How far it reaches around the line.
        radius: f32,
        /// Half the length of the line, without the round ends.
        half: f32,
    },
    /// A cylinder around the y axis. It is made of 24 flat sides, so it rolls a little roughly.
    Cylinder {
        /// Radius.
        radius: f32,
        /// Half its height.
        half: f32,
    },
    /// A convex solid.
    Hull(Arc<Hull>),
    /// Everything behind a plane without end. Only for bodies that forces do not move.
    Floor {
        /// The way out of it.
        normal: Vec3,
        /// How far along the normal the plane is.
        offset: f32,
    },
    /// The surface of any solid. Only for bodies that forces do not move.
    Mesh(Arc<Mesh>),
}

/// What a shape is for the tests between shapes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Core {
    /// Everything within a radius of a hull.
    Round(Arc<Hull>, f32),
    Floor(Vec3, f32),
    Mesh(Arc<Mesh>),
}

/// One of the shapes a body is made of, and where it is on the body.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    shape: Shape,
    offset: Vec3,
    rotation: Quat,
    core: Core,
}

impl Piece {
    /// A shape at a body's origin. `None` when its size is not one a body can have.
    pub fn new(shape: Shape) -> Option<Piece> {
        Piece::at(shape, Vec3::ZERO, Quat::IDENTITY)
    }

    /// A shape somewhere else on the body, turned by `rotation`.
    pub fn at(shape: Shape, offset: Vec3, rotation: Quat) -> Option<Piece> {
        let ok = |v: f32| v.is_finite() && v > 0.0 && v <= MAX_EXTENT;
        let core = match &shape {
            Shape::Sphere { radius } => {
                ok(*radius).then(|| Core::Round(Arc::new(Hull::point()), *radius))
            }
            Shape::Box { half } => (ok(half.x) && ok(half.y) && ok(half.z))
                .then(|| Hull::cuboid(*half))
                .flatten()
                .map(|h| Core::Round(Arc::new(h), 0.0)),
            Shape::Capsule { radius, half } => {
                let long = half.is_finite() && (0.0..=MAX_EXTENT).contains(half);
                (ok(*radius) && long).then(|| {
                    let line = if *half > radius * 1e-4 {
                        Hull::line(*half)
                    } else {
                        Hull::point()
                    };
                    Core::Round(Arc::new(line), *radius)
                })
            }
            Shape::Cylinder { radius, half } => (ok(*radius) && ok(*half))
                .then(|| Hull::cylinder(*radius, *half))
                .flatten()
                .map(|h| Core::Round(Arc::new(h), 0.0)),
            Shape::Hull(h) => h
                .corners()
                .iter()
                .all(|p| p.length() <= MAX_EXTENT)
                .then(|| Core::Round(Arc::clone(h), 0.0)),
            Shape::Floor { normal, offset } => normal
                .normalized()
                .filter(|_| offset.is_finite() && offset.abs() <= MAX_EXTENT)
                .map(|n| Core::Floor(n, *offset)),
            Shape::Mesh(m) => Some(Core::Mesh(Arc::clone(m))),
        }?;
        let rotation = rotation.normalized()?;
        (offset.is_finite() && offset.length() <= MAX_EXTENT).then_some(Piece {
            shape,
            offset,
            rotation,
            core,
        })
    }

    /// Its shape.
    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    /// Where the shape's origin is, from the body's.
    pub fn offset(&self) -> Vec3 {
        self.offset
    }

    /// How the shape is turned on the body.
    pub fn rotation(&self) -> Quat {
        self.rotation
    }

    pub(crate) fn core(&self) -> &Core {
        &self.core
    }

    /// Whether a body that forces move can be made of it.
    pub fn solid(&self) -> bool {
        matches!(self.core, Core::Round(..))
    }

    /// How much of it there is, around its own origin.
    pub(crate) fn bulk(&self) -> Option<Bulk> {
        let round = |volume: f32, x: f32, y: f32| Bulk {
            volume,
            centre: Vec3::ZERO,
            inertia: Mat3::diagonal(Vec3::new(x, y, x)),
        };
        match (&self.shape, &self.core) {
            (Shape::Sphere { radius: r }, _) => {
                let i = 0.4 * r * r;
                Some(round(4.0 / 3.0 * PI * r * r * r, i, i))
            }
            (Shape::Capsule { radius: r, half: h }, _) => {
                let (rod, ends) = (2.0 * PI * r * r * h, 4.0 / 3.0 * PI * r * r * r);
                let volume = rod + ends;
                let along = (rod * 0.5 + ends * 0.4) * r * r / volume;
                let across = (rod * (0.25 * r * r + h * h / 3.0)
                    + ends * (0.4 * r * r + h * h + 0.75 * h * r))
                    / volume;
                Some(round(volume, across, along))
            }
            (_, Core::Round(h, _)) => Some(h.bulk),
            _ => None,
        }
    }

    /// The smallest it is across.
    pub(crate) fn slim(&self) -> f32 {
        match &self.core {
            Core::Round(h, r) => {
                let (lo, hi) = around(h.corners().iter().copied());
                let size = hi - lo;
                size.x.min(size.y).min(size.z) + r * 2.0
            }
            _ => f32::INFINITY,
        }
    }

    /// The parts of it that reach into `within`, for a body at `position` turned by `rotation`.
    pub(crate) fn put(
        &self,
        position: Vec3,
        rotation: Quat,
        within: &Region,
        out: &mut Vec<Placed>,
    ) {
        let turn = rotation * self.rotation;
        let at = position + rotation.rotate(self.offset);
        match &self.core {
            Core::Round(hull, radius) => {
                let one = Placed {
                    points: hull.corners.iter().map(|p| at + turn.rotate(*p)).collect(),
                    normals: hull.faces.iter().map(|f| turn.rotate(f.normal)).collect(),
                    hull: Arc::clone(hull),
                    radius: *radius,
                    floor: None,
                    sheet: None,
                };
                if within.reaches(one.bounds()) {
                    out.push(one);
                }
            }
            Core::Floor(normal, offset) => {
                let n = turn.rotate(*normal);
                out.push(Placed {
                    points: Vec::new(),
                    normals: Vec::new(),
                    hull: Arc::new(Hull::point()),
                    radius: 0.0,
                    floor: Some((n, offset + at.dot(n))),
                    sheet: None,
                });
            }
            Core::Mesh(mesh) => {
                let back = turn.conjugate();
                let own = Region {
                    bounds: carried(within.bounds, |p| back.rotate(p - at)),
                    motion: back.rotate(within.motion),
                };
                mesh.within(&own, |t| {
                    let n = turn.rotate(t.normal);
                    out.push(Placed {
                        points: t.corners.iter().map(|p| at + turn.rotate(*p)).collect(),
                        normals: vec![n, -n],
                        hull: Arc::clone(mesh.triangle()),
                        radius: 0.0,
                        floor: None,
                        sheet: Some(Sheet {
                            ridges: t.ridges,
                            both: mesh.both(),
                        }),
                    });
                });
            }
        }
    }

    /// The bounds of all of it.
    pub(crate) fn bounds(&self, position: Vec3, rotation: Quat) -> Bounds {
        let turn = rotation * self.rotation;
        let at = position + rotation.rotate(self.offset);
        match &self.core {
            Core::Round(hull, radius) => {
                let r = Vec3::new(*radius, *radius, *radius);
                let (lo, hi) = around(hull.corners.iter().map(|p| at + turn.rotate(*p)));
                (lo - r, hi + r)
            }
            Core::Floor(..) => (NOWHERE.1, NOWHERE.0),
            Core::Mesh(mesh) => carried(mesh.bounds(), |p| at + turn.rotate(p)),
        }
    }
}

/// What is known of a triangle that is part of a surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sheet {
    /// Whether something can get caught on each of its edges: not where the surface goes on flat.
    pub(crate) ridges: [bool; 3],
    /// Whether it stops things from behind too.
    pub(crate) both: bool,
}

/// A convex part of a body where it stands in the world.
#[derive(Clone, Debug)]
pub struct Placed {
    pub(crate) points: Vec<Vec3>,
    pub(crate) normals: Vec<Vec3>,
    pub(crate) hull: Arc<Hull>,
    pub(crate) radius: f32,
    pub(crate) floor: Option<(Vec3, f32)>,
    pub(crate) sheet: Option<Sheet>,
}

impl Placed {
    /// A single point.
    pub(crate) fn point(at: Vec3) -> Placed {
        Placed {
            points: vec![at],
            normals: Vec::new(),
            hull: Arc::new(Hull::point()),
            radius: 0.0,
            floor: None,
            sheet: None,
        }
    }

    pub(crate) fn shift(&mut self, by: Vec3) {
        for p in &mut self.points {
            *p = *p + by;
        }
        if let Some((n, offset)) = &mut self.floor {
            *offset += n.dot(by);
        }
    }

    pub(crate) fn bounds(&self) -> Bounds {
        if self.floor.is_some() {
            return (NOWHERE.1, NOWHERE.0);
        }
        let r = Vec3::new(self.radius, self.radius, self.radius);
        let (lo, hi) = around(self.points.iter().copied());
        (lo - r, hi + r)
    }

    pub(crate) fn middle(&self) -> Vec3 {
        let sum = self.points.iter().fold(Vec3::ZERO, |s, p| s + *p);
        sum / self.points.len().max(1) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_that_make_no_sense_are_refused() {
        for shape in [
            Shape::Sphere { radius: 0.0 },
            Shape::Sphere { radius: f32::NAN },
            Shape::Box {
                half: Vec3::new(1.0, -1.0, 1.0),
            },
            Shape::Capsule {
                radius: 1.0,
                half: -1.0,
            },
            Shape::Cylinder {
                radius: 1.0,
                half: f32::INFINITY,
            },
            Shape::Floor {
                normal: Vec3::ZERO,
                offset: 0.0,
            },
        ] {
            assert!(Piece::new(shape.clone()).is_none(), "{shape:?}");
        }
        let ball = Shape::Sphere { radius: 1.0 };
        let far = Vec3::X * 1e9;
        assert!(Piece::at(ball.clone(), far, Quat::IDENTITY).is_none());
        let none = Quat {
            w: 0.0,
            ..Quat::IDENTITY
        };
        assert!(Piece::at(ball, Vec3::ZERO, none).is_none());
    }

    #[test]
    fn a_capsule_weighs_as_much_as_its_parts() {
        // Against adding up thin slices of it.
        let (r, h) = (0.5_f32, 1.0_f32);
        let piece = Piece::new(Shape::Capsule { radius: r, half: h }).unwrap();
        let bulk = piece.bulk().unwrap();
        let (mut volume, mut along, mut across) = (0.0_f64, 0.0_f64, 0.0_f64);
        let n = 20_000;
        for i in 0..n {
            let y = -(h + r) + 2.0 * (h + r) * (i as f32 + 0.5) / n as f32;
            let out = (y.abs() - h).max(0.0);
            let wide = f64::from(r * r - out * out).max(0.0);
            let slice = std::f64::consts::PI * wide * f64::from(2.0 * (h + r)) / f64::from(n);
            volume += slice;
            along += slice * wide / 2.0;
            across += slice * (wide / 4.0 + f64::from(y * y));
        }
        assert!((f64::from(bulk.volume) - volume).abs() < 1e-3);
        assert!((f64::from(bulk.inertia.y.y) - along / volume).abs() < 1e-3);
        assert!((f64::from(bulk.inertia.x.x) - across / volume).abs() < 1e-3);
    }
}
