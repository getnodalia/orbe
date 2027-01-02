// SPDX-License-Identifier: MIT
//! Where the 3D camera of a game sees the places of the scene, and what a place of the screen
//! looks at.

use crate::sound::listener;
use orbe_collision::space::world_transform;
use orbe_core::{Handle, Variant};
use orbe_math::{Mat4, Vec2, Vec3};
use orbe_scene::{Node, SceneTree};

/// The camera being looked through, as `orbe-render3d` reads it.
pub(crate) struct Eye {
    world: Mat4,
    into: Mat4,
    near: f32,
    far: f32,
    /// Whether it shows things as large wherever they stand.
    flat: bool,
    /// Half of what it sees to the sides and up: in all when it is flat, and one unit away from it
    /// when it is not.
    half: Vec2,
    /// How far the middle of its picture is from straight ahead, one unit away.
    aside: Vec2,
}

fn number(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<f32> {
    let v = match tree.property(h, key)? {
        Variant::Float(f) => *f as f32,
        Variant::Int(i) => *i as f32,
        _ => return None,
    };
    v.is_finite().then_some(v)
}

impl Eye {
    /// The camera of `tree`, for a screen `aspect` times as wide as it is high. None without one.
    pub(crate) fn of(tree: &SceneTree, aspect: f32) -> Option<Eye> {
        let camera = listener(tree)?;
        let number = |key| number(tree, camera, key);
        let over = |key, usual: f32| number(key).filter(|v| *v > 0.0).unwrap_or(usual);
        let moved = Vec3::new(
            number("h_offset").unwrap_or(0.0),
            number("v_offset").unwrap_or(0.0),
            0.0,
        );
        let world = world_transform(tree, camera) * Mat4::from_translation(moved);
        let fov = number("fov").filter(|f| *f > 1.0 && *f < 179.0);
        let near = over("near", 0.05);
        let kind = number("projection").unwrap_or(0.0);
        let flat = kind == 1.0;
        let mut aside = Vec2::ZERO;
        let mut high = (fov.unwrap_or(70.0).to_radians() / 2.0).tan();
        if flat {
            high = over("size", 10.0) / 2.0;
        } else if kind == 2.0 {
            if let Some(Variant::Vec2(off)) = tree.property(camera, "frustum_offset") {
                aside = if off.is_finite() { *off / near } else { aside };
            }
            high = number("size")
                .filter(|s| *s > 0.0)
                .map_or(high, |size| size / near / 2.0);
        }
        // Its angle and its size may be told from side to side.
        if number("keep_aspect") == Some(0.0) {
            high /= aspect;
        }
        let half = Vec2::new(high * aspect, high);
        let sees = half.is_finite() && half.x > 0.0 && half.y > 0.0;
        sees.then_some(Eye {
            into: world.inverse()?,
            world,
            near,
            far: over("far", 4000.0).max(near * 1.01),
            flat,
            half,
            aside,
        })
    }

    /// How wide the picture is where `away` from the camera, as a part of `half`.
    fn widens(&self, away: f32) -> f32 {
        if self.flat {
            1.0
        } else {
            away
        }
    }

    /// From where and up to where the camera looks through a place of its picture, which goes from
    /// -1 to 1 both ways and up.
    pub(crate) fn way(&self, at: Vec2) -> (Vec3, Vec3) {
        let place = |away: f32| {
            let much = self.widens(away);
            let (x, y) = (at.x * self.half.x, at.y * self.half.y);
            let p = if self.flat {
                Vec3::new(x, y, -away)
            } else {
                Vec3::new((x + self.aside.x) * much, (y + self.aside.y) * much, -away)
            };
            self.world.transform_point(p)
        };
        (place(self.near), place(self.far))
    }

    /// A place of the scene as the camera has it: to its right, up, and how far ahead.
    fn inside(&self, p: Vec3) -> Vec3 {
        let p = self.into.transform_point(p);
        // One that looks past the middle has what it sees leaning to a side.
        Vec3::new(p.x + p.z * self.aside.x, p.y + p.z * self.aside.y, -p.z)
    }

    /// Where on the picture a place of the scene is, as [`Eye::way`] takes it, also when that is
    /// out of it. None behind the camera.
    pub(crate) fn place(&self, p: Vec3) -> Option<Vec2> {
        let p = self.inside(p);
        let much = self.widens(p.z);
        let at = Vec2::new(p.x / (much * self.half.x), p.y / (much * self.half.y));
        (p.z > self.near && at.is_finite()).then_some(at)
    }

    /// Whether all of `corners` are past one same side of what the camera sees.
    pub(crate) fn misses(&self, corners: &[Vec3]) -> bool {
        let all: Vec<Vec3> = corners.iter().map(|p| self.inside(*p)).collect();
        let wide = |p: &Vec3| self.half * self.widens(p.z);
        let sides: [&dyn Fn(&Vec3) -> f32; 6] = [
            &|p| self.near - p.z,
            &|p| p.z - self.far,
            &|p| p.x - wide(p).x,
            &|p| -p.x - wide(p).x,
            &|p| p.y - wide(p).y,
            &|p| -p.y - wide(p).y,
        ];
        sides.iter().any(|past| all.iter().all(|p| past(p) > 0.0))
    }
}

/// The camera of `tree` and the screen it is seen on.
fn on_screen(tree: &SceneTree) -> Option<(Eye, Vec2)> {
    let screen = tree.screen();
    let good = screen.is_finite() && screen.x > 0.0 && screen.y > 0.0;
    if !good {
        return None;
    }
    Some((Eye::of(tree, screen.x / screen.y)?, screen))
}

/// From where and up to where the camera looks through a place of the screen.
pub(crate) fn through(tree: &SceneTree, at: Vec2) -> Option<(Vec3, Vec3)> {
    let (eye, screen) = on_screen(tree)?;
    let at = Vec2::new(at.x / screen.x * 2.0 - 1.0, 1.0 - at.y / screen.y * 2.0);
    let (from, to) = eye.way(at);
    (from.is_finite() && to.is_finite()).then_some((from, to))
}

/// Where on the screen a place of the scene is seen, or would be past its edges.
pub(crate) fn seen_at(tree: &SceneTree, place: Vec3) -> Option<Vec2> {
    let (eye, screen) = on_screen(tree)?;
    let at = eye.place(place)?;
    Some(Vec2::new(
        (at.x + 1.0) * 0.5 * screen.x,
        (1.0 - at.y) * 0.5 * screen.y,
    ))
}
