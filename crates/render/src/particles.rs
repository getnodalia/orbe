// SPDX-License-Identifier: MIT
//! What flat emitters draw: a picture or a small square per particle, and ribbons for their trails.

use std::sync::Arc;

use orbe_collision::{figure, has_shapes, is_shape, pieces, sources, world_transform, Pose};
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Mat4, Transform2D, Vec2, Vec3};
use orbe_particles::{Particle, Patch, Source, Surroundings};
use orbe_physics::{Piece, Placed, Still};
use orbe_scene::{Node, SceneTree};

use crate::draw::{polygon, sprite, FULL_UV};
use crate::mesh::triangulate;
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
    around: &Surroundings,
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
        around,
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

/// What stands still in the scene for its flat emitters to bounce on, when any does, and the
/// shapes they are born all over.
pub(crate) fn around(tree: &SceneTree, textures: &Textures) -> Surroundings {
    let place = |n| Mat4::from_flat(world_transform(tree, n));
    let around = Surroundings::default().with_shapes(tree, place, |n| shape_of(tree, n, textures));
    let bounces = |h: &Handle<Node>| {
        tree.node(*h)
            .is_some_and(|n| orbe_particles::is_2d(n.kind()))
            && matches!(
                tree.property(*h, "collision_mode"),
                Some(Variant::Int(1 | 2))
            )
    };
    if !tree.subtree(tree.root()).iter().any(bounces) {
        return around;
    }
    around.on(ground(tree))
}

/// The still bodies and solid tiles of a scene.
fn ground(tree: &SceneTree) -> Still {
    let mut all = Vec::new();
    for h in tree.subtree(tree.root()) {
        if orbe_tiles::is_solid(tree, h) {
            all.extend(orbe_tiles::boxes(tree, h).into_iter().map(|(at, half)| {
                Placed::new(&Piece::from(orbe_physics::Shape::Box { half }), at, 0.0)
            }));
        } else if tree.node(h).map(Node::kind) == Some("StaticBody2D") {
            let Some(at) = Pose::of(world_transform(tree, h)) else {
                continue;
            };
            let solid = pieces(tree, h).into_iter().filter(Piece::valid);
            all.extend(solid.map(|p| Placed::new(&p, at.position, at.angle)));
        }
    }
    Still::new(all)
}

/// Most cells a picture is cut into along each side.
const CELLS: f32 = 64.0;

/// What the node `h` shows, cut for particles to be born all over it: the picture of a sprite
/// where it can be seen, a polygon, or the shapes of a body or an area.
fn shape_of(tree: &SceneTree, h: Handle<Node>, textures: &Textures) -> Option<Source> {
    let kind = tree.node(h)?.kind();
    let filled = |points: &[Vec2]| -> Vec<Patch> {
        let corner = |i: &usize| points.get(*i).map(|p| Vec3::new(p.x, p.y, 0.0));
        let patch =
            |[a, b, c]: &[usize; 3]| Some(Patch::triangle([corner(a)?, corner(b)?, corner(c)?]));
        let cut = triangulate(points).unwrap_or_default();
        cut.iter().filter_map(patch).collect()
    };
    match kind {
        "Sprite2D" | "AnimatedSprite2D" => {
            let s = sprite(tree, h, textures)?;
            let [left, top, right, bottom] = s.uv;
            let texels = |long: u32, share: f32| (long as f32 * share.abs()).round();
            let across = texels(s.texture.width(), right - left).clamp(1.0, CELLS);
            let down = texels(s.texture.height(), bottom - top).clamp(1.0, CELLS);
            let cell = Vec2::new(s.size.x / across, s.size.y / down);
            let own = match tree.property(h, "color") {
                Some(Variant::Color(c)) => *c,
                _ => Color::new(1.0, 1.0, 1.0, 1.0),
            };
            let mut out = Vec::new();
            for y in 0..down as u32 {
                for x in 0..across as u32 {
                    let (x, y) = (x as f32, y as f32);
                    let u = left + (right - left) * (x + 0.5) / across;
                    let v = top + (bottom - top) * (y + 0.5) / down;
                    let [r, g, b, a] = s.texture.sample(u, v, Filter::Nearest);
                    if a < 0.1 {
                        continue;
                    }
                    let at = s.corner + Vec2::new(x * cell.x, y * cell.y);
                    out.push(Patch {
                        sides: (Vec3::X * cell.x, Vec3::Y * cell.y),
                        whole: true,
                        color: Color::new(r * own.r, g * own.g, b * own.b, a * own.a),
                        ..Patch::point(Vec3::new(at.x, at.y, 0.0))
                    });
                }
            }
            Source::new(out)
        }
        "Polygon2D" => {
            let points = crate::skin::deform(tree, h, polygon(tree, h)?);
            let color = match tree.property(h, "color") {
                Some(Variant::Color(c)) => *c,
                _ => Color::new(1.0, 1.0, 1.0, 1.0),
            };
            Source::new(filled(&points).into_iter().map(|p| Patch { color, ..p }))
        }
        kind if has_shapes(kind) || is_shape(kind) => {
            let back = world_transform(tree, h).inverse()?;
            let shapes = sources(tree, h).into_iter().flat_map(|s| {
                let own = back.then(world_transform(tree, s));
                let outlines = figure(tree, s).outline().into_iter();
                outlines
                    .filter(|(_, closed)| *closed)
                    .map(move |(points, _)| points.iter().map(|p| own.apply(*p)).collect())
            });
            Source::new(shapes.flat_map(|points: Vec<Vec2>| filled(&points)))
        }
        _ => None,
    }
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
