// SPDX-License-Identifier: MIT
//! Finding what is under a point of the picture, and where a point of the world lands on it.

use crate::lens::Lens;
use crate::scene::{Camera3d, Object, Scene3d};
use orbe_math::Vec3;

/// A half line in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    /// Where it starts.
    pub origin: Vec3,
    /// Which way it goes; a unit vector.
    pub direction: Vec3,
}

/// The first object a ray meets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Index into [`Scene3d::objects`].
    pub object: usize,
    /// How far along the ray, in world units.
    pub distance: f32,
}

impl Camera3d {
    /// The ray through the point `(u, v)` of a picture whose width over height is `aspect`. `u`
    /// runs from `0.0` at the left edge to `1.0` at the right and `v` from `0.0` at the top to
    /// `1.0` at the bottom. `None` for a camera or a point that is not a finite number.
    pub fn ray(&self, u: f32, v: f32, aspect: f32) -> Option<Ray> {
        let lens = self
            .lens(aspect)
            .filter(|_| u.is_finite() && v.is_finite())?;
        let x = (u * 2.0 - 1.0) / lens.across;
        let y = (1.0 - v * 2.0) / lens.up;
        if lens.flat {
            return Some(Ray {
                origin: self.world.transform_point(Vec3::new(x, y, 0.0)),
                direction: lens.ahead,
            });
        }
        let origin = lens.eye;
        let toward =
            self.world
                .transform_point(Vec3::new(x + self.shift[0], y + self.shift[1], -1.0));
        let direction = (toward - origin).normalized()?;
        Some(Ray { origin, direction })
    }

    /// Where `point` appears on a picture whose width over height is `aspect`, as the `(u, v)` of
    /// [`Camera3d::ray`]. `None` for a point behind the near plane.
    pub fn project(&self, point: Vec3, aspect: f32) -> Option<(f32, f32)> {
        self.view(aspect)?.point(point)
    }

    /// What projects many points onto a picture whose width over height is `aspect`. `None` for a
    /// camera that is not a place to look from.
    pub fn view(&self, aspect: f32) -> Option<View> {
        Some(View {
            inside: self.inside()?,
            lens: self.lens(aspect)?,
        })
    }
}

/// A camera made ready to project points, as the `(u, v)` of [`Camera3d::ray`].
#[derive(Clone, Copy, Debug)]
pub struct View {
    inside: orbe_math::Mat4,
    lens: Lens,
}

impl View {
    fn flat(&self, p: Vec3) -> Option<(f32, f32)> {
        let depth = self.lens.over(-p.z);
        let u = (self.lens.across * p.x / depth + 1.0) * 0.5;
        let v = (1.0 - self.lens.up * p.y / depth) * 0.5;
        (u.is_finite() && v.is_finite()).then_some((u, v))
    }

    /// Where `point` appears. `None` behind the near plane.
    pub fn point(&self, point: Vec3) -> Option<(f32, f32)> {
        let p = self.inside.transform_point(point);
        (p.is_finite() && -p.z > self.lens.near).then(|| self.flat(p))?
    }

    /// The two ends of what is seen of the line from `a` to `b`: what is behind the near plane is
    /// cut off. `None` when nothing is left.
    pub fn segment(&self, a: Vec3, b: Vec3) -> Option<[(f32, f32); 2]> {
        let [a, b] = [a, b].map(|p| self.inside.transform_point(p));
        if !(a.is_finite() && b.is_finite()) {
            return None;
        }
        let edge = -self.lens.near * 1.001;
        let cut = |from: Vec3, to: Vec3| {
            if from.z <= edge {
                from
            } else {
                from + (to - from) * ((edge - from.z) / (to.z - from.z))
            }
        };
        if a.z > edge && b.z > edge {
            return None;
        }
        Some([self.flat(cut(a, b))?, self.flat(cut(b, a))?])
    }
}

/// Distance along `ray` to the triangle `a b c`, if it crosses it in front of the origin.
fn triangle(ray: &Ray, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let ab = b - a;
    let ac = c - a;
    let p = ray.direction.cross(ac);
    let det = ab.dot(p);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    let s = ray.origin - a;
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(ab);
    let v = ray.direction.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = ac.dot(q) * inv;
    (t.is_finite() && t > 0.0).then_some(t)
}

fn nearest_in(object: &Object, ray: &Ray) -> Option<f32> {
    let mesh = &object.mesh;
    let corner = |i: u32| {
        mesh.positions()
            .get(i as usize)
            .map(|p| object.world.transform_point(*p))
    };
    let mut best: Option<f32> = None;
    for tri in mesh.indices().as_chunks::<3>().0 {
        let (Some(&i), Some(&j), Some(&k)) = (tri.first(), tri.get(1), tri.get(2)) else {
            continue;
        };
        let (Some(a), Some(b), Some(c)) = (corner(i), corner(j), corner(k)) else {
            continue;
        };
        if let Some(t) = triangle(ray, a, b, c) {
            if best.is_none_or(|b| t < b) {
                best = Some(t);
            }
        }
    }
    best
}

/// The object `ray` meets first, with both faces of every triangle counting. Objects are drawn
/// with a depth buffer, so the nearest hit is the one that is seen.
pub fn pick(scene: &Scene3d, ray: &Ray) -> Option<Hit> {
    pick_of(scene, ray, |_| true)
}

/// As [`pick`], of only the objects that `counts` says yes to.
pub fn pick_of(scene: &Scene3d, ray: &Ray, counts: impl Fn(&Object) -> bool) -> Option<Hit> {
    let mut best: Option<Hit> = None;
    for (object, o) in scene.objects.iter().enumerate() {
        if !counts(o) {
            continue;
        }
        if let Some(distance) = nearest_in(o, ray) {
            if best.is_none_or(|b| distance < b.distance) {
                best = Some(Hit { object, distance });
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_goes_behind_the_camera_is_cut_at_it() {
        let view = Camera3d::default().view(1.0).unwrap();
        let ahead = Vec3::new(0.0, -1.0, -10.0);
        let whole = view.segment(ahead, Vec3::new(1.0, -1.0, -10.0)).unwrap();
        assert_eq!(Some(whole[0]), view.point(ahead));
        let [from, to] = view.segment(ahead, Vec3::new(0.0, -1.0, 10.0)).unwrap();
        // It goes straight down, out of the picture.
        assert!((from.0 - 0.5).abs() < 1e-5 && (to.0 - 0.5).abs() < 1e-5);
        assert!(to.1 > 1.0 && view.point(Vec3::new(0.0, -1.0, 10.0)).is_none());
        let behind = Vec3::new(1.0, 1.0, 2.0);
        assert!(view.segment(behind, behind + Vec3::X).is_none());
        assert!(view.segment(ahead, Vec3::X * f32::NAN).is_none());
    }
    use crate::mesh::Mesh;
    use crate::scene::Material;
    use orbe_math::Mat4;
    use std::sync::Arc;

    fn cube(at: Vec3) -> Object {
        Object {
            mesh: Arc::new(Mesh::cuboid(Vec3::ONE).unwrap()),
            world: Mat4::from_translation(at),
            material: Material::default(),
            skin: Default::default(),
            source: None,
            facing: None,
            showing: crate::Showing::default(),
        }
    }

    fn scene(objects: Vec<Object>) -> Scene3d {
        Scene3d {
            objects,
            ..Scene3d::default()
        }
    }

    #[test]
    fn the_middle_of_the_picture_looks_straight_ahead() {
        let r = Camera3d::default().ray(0.5, 0.5, 1.5).unwrap();
        assert!((r.direction - (-Vec3::Z)).length() < 1e-5);
        assert_eq!(r.origin, Vec3::ZERO);
        let left = Camera3d::default().ray(0.0, 0.5, 1.0).unwrap();
        assert!(left.direction.x < 0.0);
        let top = Camera3d::default().ray(0.5, 0.0, 1.0).unwrap();
        assert!(top.direction.y > 0.0);
    }

    #[test]
    fn projecting_undoes_the_ray() {
        let camera = Camera3d {
            world: Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0)),
            ..Camera3d::default()
        };
        let ray = camera.ray(0.2, 0.7, 1.6).unwrap();
        let point = ray.origin + ray.direction * 9.0;
        let (u, v) = camera.project(point, 1.6).unwrap();
        assert!((u - 0.2).abs() < 1e-4 && (v - 0.7).abs() < 1e-4, "{u} {v}");
        // Behind the camera there is nowhere on the picture.
        assert!(camera.project(Vec3::new(1.0, 2.0, 10.0), 1.6).is_none());
    }

    #[test]
    fn the_nearest_object_under_the_ray_is_picked() {
        let s = scene(vec![
            cube(Vec3::new(0.0, 0.0, -10.0)),
            cube(Vec3::new(0.0, 0.0, -5.0)),
            cube(Vec3::new(4.0, 0.0, -3.0)),
        ]);
        let ray = Camera3d::default().ray(0.5, 0.5, 1.0).unwrap();
        let hit = pick(&s, &ray).unwrap();
        assert_eq!(hit.object, 1);
        assert!((hit.distance - 4.5).abs() < 1e-4, "{}", hit.distance);
    }

    #[test]
    fn empty_space_and_things_behind_are_not_picked() {
        let s = scene(vec![cube(Vec3::new(0.0, 0.0, 5.0))]);
        let ray = Camera3d::default().ray(0.5, 0.5, 1.0).unwrap();
        assert!(pick(&s, &ray).is_none());
        assert!(pick(&scene(Vec::new()), &ray).is_none());
    }

    #[test]
    fn hostile_cameras_and_points_give_no_ray() {
        let c = Camera3d::default();
        assert!(c.ray(f32::NAN, 0.5, 1.0).is_none());
        assert!(c.ray(0.5, 0.5, 0.0).is_none());
        assert!(c.ray(0.5, 0.5, f32::INFINITY).is_none());
        let flat = Camera3d { fov_y: 0.0, ..c };
        assert!(flat.ray(0.5, 0.5, 1.0).is_none());
        assert!(c.project(Vec3::new(f32::NAN, 0.0, -1.0), 1.0).is_none());
    }
}
