// SPDX-License-Identifier: MIT
//! 2D lights: `PointLight2D` and `DirectionalLight2D`.
//!
//! While a scene has a light that is on, each point of the world is shown as its own colour times
//! the darkness of the scene (its `CanvasModulate`, or white) plus the light that reaches it, so
//! lights add up. What a canvas layer holds is not lit, nor is the background behind everything.
//! A light with `shadow_enabled` does not reach past the edges of the `LightOccluder2D` nodes
//! (their closed `polygon`); shadows have sharp edges and sun-like lights cast none.

use std::sync::Arc;

use orbe_core::{Handle, Variant};
use orbe_math::Color;
use orbe_math::{Transform2D, Vec2};
use orbe_scene::{Node, SceneTree};

use crate::draw::Camera;
use crate::texture::{Filter, Texture, Textures};

/// How far a point light without a picture reaches, in its own pixels, at `texture_scale` 1.
pub const PLAIN_RADIUS: f32 = 128.0;

/// Most lights one scene is lit with; later ones are left out.
pub const MAX_LIGHTS: usize = 128;

/// Most occluder edges a scene casts shadows with; later ones are left out.
pub const MAX_WALLS: usize = 512;

/// One point light.
#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    /// From world points to the light's own, with the light's middle at zero.
    pub to_local: Transform2D,
    /// Half the width and height of what it lights, in its own pixels.
    pub half: Vec2,
    /// Colour times energy, in linear light.
    pub color: [f32; 3],
    /// The picture that shapes it; without one it fades evenly from the middle.
    pub texture: Option<Arc<Texture>>,
    /// Where its shadows are cast from, if it casts any.
    pub shadows_from: Option<Vec2>,
}

/// How a lit scene is shaded.
#[derive(Clone, Debug, PartialEq)]
pub struct Lighting {
    /// What every point of the world gets: the darkness of the scene and its sun-like lights.
    pub ambient: [f32; 3],
    /// The lights that stand somewhere.
    pub lights: Vec<Light>,
    /// The occluder edges, in world points.
    pub walls: Vec<(Vec2, Vec2)>,
}

fn number(tree: &SceneTree, h: Handle<Node>, key: &str, unset: f32) -> f32 {
    match tree.property(h, key) {
        Some(Variant::Float(v)) if v.is_finite() => *v as f32,
        Some(Variant::Int(v)) => *v as f32,
        _ => unset,
    }
}

/// Colour times energy of the light node `h`, or `None` when it is switched off.
fn shine(tree: &SceneTree, h: Handle<Node>) -> Option<[f32; 3]> {
    if matches!(tree.property(h, "enabled"), Some(Variant::Bool(false))) {
        return None;
    }
    let c = match tree.property(h, "color") {
        Some(Variant::Color(c)) => *c,
        _ => Color::new(1.0, 1.0, 1.0, 1.0),
    };
    let energy = number(tree, h, "energy", 1.0).clamp(0.0, 16.0);
    let part = |v: f32| {
        if v.is_finite() {
            v.max(0.0) * energy * c.a.clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    Some([part(c.r), part(c.g), part(c.b)])
}

/// The point light of the node `h`, standing at `world`.
pub(crate) fn point(
    tree: &SceneTree,
    textures: &Textures,
    h: Handle<Node>,
    world: Transform2D,
) -> Option<Light> {
    let color = shine(tree, h)?;
    let texture = match tree.property(h, "texture") {
        Some(Variant::Str(path)) => textures.get(path),
        _ => None,
    };
    let scale = number(tree, h, "texture_scale", 1.0);
    let offset = match tree.property(h, "offset") {
        Some(Variant::Vec2(v)) if v.is_finite() => *v,
        _ => Vec2::ZERO,
    };
    let half = match &texture {
        Some(t) => Vec2::new(t.width() as f32 / 2.0, t.height() as f32 / 2.0),
        None => Vec2::new(PLAIN_RADIUS, PLAIN_RADIUS),
    };
    let half = Vec2::new(half.x * scale, half.y * scale);
    if !(half.x > 0.0 && half.y > 0.0 && half.is_finite()) {
        return None;
    }
    let placed = world.then(Transform2D::from_rotation_scale_origin(
        0.0,
        Vec2::ONE,
        offset,
    ));
    let shadows = matches!(
        tree.property(h, "shadow_enabled"),
        Some(Variant::Bool(true))
    );
    Some(Light {
        to_local: placed.inverse()?,
        half,
        color,
        texture,
        shadows_from: shadows.then_some(world.origin),
    })
}

/// Adds the edges of the closed outline `points`, standing at `world`, to `walls`.
pub(crate) fn wall(points: &[Vec2], world: Transform2D, walls: &mut Vec<(Vec2, Vec2)>) {
    let mut from = points.last().map(|p| world.apply(*p));
    for point in points {
        let to = world.apply(*point);
        if let Some(from) = from {
            if walls.len() < MAX_WALLS && from.is_finite() && to.is_finite() {
                walls.push((from, to));
            }
        }
        from = Some(to);
    }
}

/// Whether the straight way from `a` to `b` crosses the edge from `c` to `d`.
fn crosses(a: Vec2, b: Vec2, (c, d): (Vec2, Vec2)) -> bool {
    let side = |o: Vec2, p: Vec2, q: Vec2| (p.x - o.x) * (q.y - o.y) - (p.y - o.y) * (q.x - o.x);
    side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
}

/// What a `DirectionalLight2D` adds everywhere.
pub(crate) fn sun(tree: &SceneTree, h: Handle<Node>) -> Option<[f32; 3]> {
    shine(tree, h)
}

impl Light {
    /// The light that reaches the world point `at`.
    fn at(&self, at: Vec2) -> Option<[f32; 3]> {
        let p = self.to_local.apply(at);
        let (x, y) = (p.x / self.half.x, p.y / self.half.y);
        if !(x.abs() <= 1.0 && y.abs() <= 1.0) {
            return None;
        }
        match &self.texture {
            Some(t) => {
                let s = t.sample((x + 1.0) / 2.0, (y + 1.0) / 2.0, Filter::Linear);
                Some([
                    self.color[0] * s[0] * s[3],
                    self.color[1] * s[1] * s[3],
                    self.color[2] * s[2] * s[3],
                ])
            }
            None => {
                let reach = (1.0 - (x * x + y * y)).max(0.0);
                Some(self.color.map(|c| c * reach * reach))
            }
        }
    }
}

impl Lighting {
    /// What multiplies the colour of each pixel of a `width` by `height` image, rows from the top,
    /// seen through `camera`.
    pub(crate) fn map(&self, camera: Option<Camera>, width: u32, height: u32) -> Vec<[f32; 3]> {
        let half = Vec2::new(width as f32 / 2.0, height as f32 / 2.0);
        let view = camera.map(|c| (c.eye(width, height), c.zoom));
        let mut map = Vec::with_capacity(width as usize * height as usize);
        for y in 0..height {
            for x in 0..width {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let world = match view {
                    Some((centre, zoom)) => Vec2::new(
                        (p.x - half.x) / zoom.x + centre.x,
                        (p.y - half.y) / zoom.y + centre.y,
                    ),
                    None => p,
                };
                let mut sum = self.ambient;
                for light in &self.lights {
                    let Some(added) = light.at(world) else {
                        continue;
                    };
                    let hidden = light
                        .shadows_from
                        .is_some_and(|from| self.walls.iter().any(|w| crosses(from, world, *w)));
                    if hidden {
                        continue;
                    }
                    for (s, a) in sum.iter_mut().zip(added) {
                        *s += a;
                    }
                }
                map.push(sum);
            }
        }
        map
    }
}
