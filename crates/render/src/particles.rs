// SPDX-License-Identifier: MIT
//! What flat emitters draw: a picture or a small square per particle, and ribbons for their trails.

use std::sync::Arc;

use orbe_collision::world_transform;
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Mat4, Transform2D, Vec2, Vec3};
use orbe_particles::{Particle, Surroundings};
use orbe_scene::{Node, SceneTree};

use crate::draw::FULL_UV;
use crate::{Filter, Shape, Texture, Textures};

/// Side of the square a particle without a picture is, and width of its trail.
const PLAIN: f32 = 4.0;
/// How much two stretches of a trail may bend for their ends to be joined.
const JOINED: f32 = 0.7;

/// How the particles of one emitter look.
struct Look {
    texture: Option<Arc<Texture>>,
    filter: Filter,
    size: Vec2,
}

/// The shapes the emitter `h`, placed at `world`, draws, each with its place and colour.
pub(crate) fn shapes(
    tree: &SceneTree,
    h: Handle<Node>,
    textures: &Textures,
    world: Transform2D,
) -> Vec<(Transform2D, Shape, Color)> {
    let texture = match tree.property(h, "texture") {
        Some(Variant::Str(path)) => textures.get(path),
        _ => None,
    };
    let look = Look {
        size: texture.as_ref().map_or(Vec2::new(PLAIN, PLAIN), |t| {
            Vec2::new(t.width() as f32, t.height() as f32)
        }),
        texture,
        filter: match tree.property(h, "texture_filter") {
            Some(Variant::Str(s)) if s == "linear" => Filter::Linear,
            _ => Filter::Nearest,
        },
    };
    let trails = matches!(tree.property(h, "trail_enabled"), Some(Variant::Bool(true)));
    // The particles are where the tree says; `outer` is what moves their emitter besides that,
    // such as the layer it is on.
    let place = world_transform(tree, h);
    let Some(outer) = place.inverse().map(|back| world.then(back)) else {
        return Vec::new();
    };
    let live = orbe_particles::live_in(
        tree,
        h,
        &|n| Mat4::from_flat(world_transform(tree, n)),
        &Surroundings::default(),
    );
    let mut out = Vec::new();
    for q in &live {
        if trails {
            look.trail(q, outer, &mut out);
        } else {
            out.push(look.particle(q, outer));
        }
    }
    out
}

fn flat(v: Vec3) -> Vec2 {
    Vec2::new(v.x, v.y)
}

impl Look {
    fn shape(&self, size: Vec2, uv: [f32; 4]) -> Shape {
        match &self.texture {
            Some(texture) => Shape::Sprite {
                size,
                texture: Arc::clone(texture),
                filter: self.filter,
                uv,
            },
            None => Shape::Rect(size),
        }
    }

    fn particle(&self, q: &Particle, outer: Transform2D) -> (Transform2D, Shape, Color) {
        let size = self.size * q.scale;
        let placed = Transform2D {
            origin: flat(q.position),
            ..q.basis.to_flat()
        };
        let turned = Transform2D::from_rotation_scale_origin(q.rotation, Vec2::ONE, Vec2::ZERO);
        let middle = turned.apply_vector(size * -0.5);
        let world = outer.then(placed).then(Transform2D {
            origin: middle,
            ..turned
        });
        (world, self.shape(size, FULL_UV), q.color)
    }

    /// The ribbon behind `q`, narrower towards its end, in one piece a stretch.
    fn trail(&self, q: &Particle, outer: Transform2D, out: &mut Vec<(Transform2D, Shape, Color)>) {
        let places: Vec<Vec2> = std::iter::once(&q.position)
            .chain(&q.trail)
            .map(|p| flat(*p))
            .collect();
        let pieces = places.len().saturating_sub(1);
        let wide = self.size.x * q.scale * q.basis.to_flat().x.length();
        // Which way each stretch goes, from its tail to its head.
        let ways: Vec<Option<Vec2>> = places
            .windows(2)
            .map(|p| match p {
                [head, tail] => (*head - *tail).normalized(),
                _ => None,
            })
            .collect();
        let half = |i: usize| wide * 0.5 * (1.0 - i as f32 / pieces.max(1) as f32);
        // Across the ribbon at one of the ends of a stretch that goes `way`.
        let across = |i: usize, way: Vec2, other: Option<Option<Vec2>>, long: f32| {
            let own = Vec2::new(-way.y, way.x);
            let joined = other
                .flatten()
                .filter(|o| o.dot(way) > JOINED && half(i) < long)
                .and_then(|o| (way + o).normalized())
                .map(|w| Vec2::new(-w.y, w.x));
            joined.unwrap_or(own) * half(i)
        };
        for (i, pair) in places.windows(2).enumerate() {
            let (&[head, tail], Some(Some(way))) = (pair, ways.get(i).copied()) else {
                continue;
            };
            let long = (head - tail).length();
            if self.texture.is_some() {
                let wide = half(i) + half(i + 1);
                let turn = way.x.atan2(-way.y);
                let world = Transform2D::from_rotation_scale_origin(turn, Vec2::ONE, head);
                let world = world.then(Transform2D {
                    origin: Vec2::new(wide * -0.5, 0.0),
                    ..Transform2D::IDENTITY
                });
                let at = |i: usize| i as f32 / pieces as f32;
                let shape = self.shape(Vec2::new(wide, long), [0.0, at(i), 1.0, at(i + 1)]);
                out.push((outer.then(world), shape, q.color));
                continue;
            }
            let before = i.checked_sub(1).and_then(|j| ways.get(j)).copied();
            let a = across(i, way, before, long);
            let b = across(i + 1, way, ways.get(i + 1).copied(), long);
            let sides = vec![head + a, head - a, tail - b, tail + b];
            out.push((outer, Shape::Polygon(sides), q.color));
        }
    }
}
