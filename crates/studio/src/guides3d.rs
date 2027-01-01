// SPDX-License-Identifier: MIT
//! What the 3D view draws for the nodes that have no picture of their own: the shapes of bodies
//! and areas, rays, and the places of joints, cameras and lights.

use orbe_collision::space::{
    figure, has_shapes, is_shape, sources, vector, world_transform, Figure,
};
use orbe_collision::{flag, route};
use orbe_core::{Handle, Variant};
use orbe_math::{Mat4, Vec3};
use orbe_render3d::{Camera3d, Models};
use orbe_scene::{Node, SceneTree};

/// Most nodes that get a guide, and most lines all of them have together.
const MAX_GUIDES: usize = 4096;
const MAX_LINES: usize = 60_000;
/// How many times as wide as high the picture of a camera is taken to be.
const WIDE: f32 = 16.0 / 9.0;
/// How near, in points, a click must be to a line and to the middle of a sign to take it.
const NEAR: f32 = 6.0;
pub const SIGN: f32 = 12.0;

/// How to show one node.
#[derive(Clone, Debug, PartialEq)]
pub struct Guide {
    pub node: Handle<Node>,
    /// The body or area the node gives its shape to, or the node itself.
    pub owner: Handle<Node>,
    pub look: Looks,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Looks {
    /// Lines in the scene. They do not count when `active` is false.
    Lines {
        lines: Vec<(Vec3, Vec3)>,
        active: bool,
    },
    /// The sign of a node of `kind`, and the lines that show how far it reaches, drawn while it
    /// is chosen.
    Sign {
        at: Vec3,
        kind: String,
        reach: Vec<(Vec3, Vec3)>,
    },
}

fn placed(figure: &Figure, by: Mat4) -> Vec<(Vec3, Vec3)> {
    let at = |p: Vec3| by.transform_point(p);
    let lines = figure.lines().into_iter().map(|(a, b)| (at(a), at(b)));
    lines
        .filter(|(a, b)| a.is_finite() && b.is_finite())
        .collect()
}

/// The line a `Path3D` draws, with a small cross on each of its points.
fn way(tree: &SceneTree, h: Handle<Node>) -> Vec<(Vec3, Vec3)> {
    let world = world_transform(tree, h);
    let there = |points: Vec<Vec3>| -> Vec<Vec3> {
        let points = points.into_iter().map(|p| world.transform_point(p));
        points.filter(|p| p.is_finite()).take(MAX_GUIDES).collect()
    };
    let mut lines = Vec::new();
    for p in there(route::places(tree, h, "points")) {
        for side in [Vec3::X, Vec3::Y, Vec3::Z] {
            lines.push((p - side * 0.08, p + side * 0.08));
        }
    }
    let points = there(route::whole(tree, h));
    lines.extend(points.windows(2).filter_map(|pair| match pair {
        [a, b] => Some((*a, *b)),
        _ => None,
    }));
    lines
}

/// The shape of what particles bounce on or are pulled by.
fn around(tree: &SceneTree, h: Handle<Node>, kind: &str) -> Option<Figure> {
    let half = || vector(tree, h, "size").map_or(Vec3::ONE, |size| size * 0.5);
    let radius = || match tree.property(h, "radius") {
        Some(Variant::Float(r)) => *r as f32,
        Some(Variant::Int(r)) => *r as f32,
        _ => 1.0,
    };
    match kind {
        "GPUParticlesCollisionBox3D" | "GPUParticlesAttractorBox3D" => {
            Some(Figure::Box { half: half() })
        }
        "GPUParticlesCollisionSphere3D" | "GPUParticlesAttractorSphere3D" => {
            Some(Figure::Sphere { radius: radius() })
        }
        _ => None,
    }
}

fn has_sign(kind: &str) -> bool {
    matches!(kind, "Camera3D" | "ReflectionProbe" | "Decal" | "FogVolume")
        || kind.ends_with("Light3D")
        || kind.ends_with("Joint3D")
}

/// How far a light reaches and which way it shines.
fn reach(tree: &SceneTree, h: Handle<Node>, kind: &str) -> Vec<(Vec3, Vec3)> {
    let number = |key: &str, default: f32| match tree.property(h, key) {
        Some(Variant::Float(v)) if v.is_finite() => *v as f32,
        Some(Variant::Int(v)) => *v as f32,
        _ => default,
    };
    let world = world_transform(tree, h);
    let at = world.transform_point(Vec3::ZERO);
    let axis = |v: Vec3| world.transform_vector(v).normalized();
    let (Some(x), Some(y), Some(ahead)) = (axis(Vec3::X), axis(Vec3::Y), axis(-Vec3::Z)) else {
        return Vec::new();
    };
    let circle = |centre: Vec3, a: Vec3, b: Vec3, radius: f32| {
        const STEPS: u8 = 32;
        let point = move |i: u8| {
            let turn = f32::from(i) / f32::from(STEPS) * std::f32::consts::TAU;
            centre + (a * turn.cos() + b * turn.sin()) * radius
        };
        (0..STEPS).map(move |i| (point(i), point(i + 1)))
    };
    let mut lines: Vec<(Vec3, Vec3)> = Vec::new();
    match kind {
        "OmniLight3D" => {
            let range = number("omni_range", 5.0).max(0.0);
            lines.extend(circle(at, Vec3::X, Vec3::Y, range));
            lines.extend(circle(at, Vec3::Y, Vec3::Z, range));
            lines.extend(circle(at, Vec3::Z, Vec3::X, range));
        }
        "SpotLight3D" => {
            let range = number("spot_range", 5.0).max(0.0);
            let angle = number("spot_angle", 45.0).clamp(1.0, 179.0).to_radians();
            let centre = at + ahead * (range * angle.cos());
            let radius = range * angle.sin();
            lines.extend(circle(centre, x, y, radius));
            for side in [x, -x, y, -y] {
                lines.push((at, centre + side * radius));
            }
        }
        // Its sides, and how far ahead of each corner it reaches.
        "AreaLight3D" => {
            let range = number("area_range", 5.0).max(0.0);
            let size = match tree.property(h, "area_size") {
                Some(Variant::Vec2(v)) => *v,
                _ => orbe_math::Vec2::new(1.0, 1.0),
            };
            let corner = |a: f32, b: f32| {
                world.transform_point(Vec3::new(size.x * a, size.y * b, 0.0) * 0.5)
            };
            let corners = [
                corner(-1.0, -1.0),
                corner(1.0, -1.0),
                corner(1.0, 1.0),
                corner(-1.0, 1.0),
            ];
            for (&a, &b) in corners.iter().zip(corners.iter().cycle().skip(1)) {
                lines.push((a, b));
                lines.push((a + ahead * range, b + ahead * range));
                lines.push((a, a + ahead * range));
            }
        }
        // The room it is for, and a cross where it looks from when that is not the middle.
        "ReflectionProbe" => {
            let half = vector(tree, h, "size").unwrap_or(Vec3::new(20.0, 20.0, 20.0)) * 0.5;
            lines.extend(placed(&Figure::Box { half }, world));
            let from = vector(tree, h, "origin_offset").unwrap_or(Vec3::ZERO);
            if from != Vec3::ZERO {
                let from = world.transform_point(from);
                for side in [Vec3::X, Vec3::Y, Vec3::Z] {
                    lines.push((from - side * 0.2, from + side * 0.2));
                }
            }
        }
        // Its box, and the way it is thrown.
        "Decal" => {
            let half = vector(tree, h, "size").unwrap_or(Vec3::new(2.0, 2.0, 2.0)) * 0.5;
            lines.extend(placed(&Figure::Box { half }, world));
            let point = |x: f32, y: f32| world.transform_point(Vec3::new(x, y * half.y, 0.0));
            let (wing, tip) = (half.x * 0.15, point(0.0, -1.0));
            lines.push((point(0.0, 1.0), tip));
            lines.push((point(wing, -0.7), tip));
            lines.push((point(-wing, -0.7), tip));
        }
        // The room its cloud takes, which has no end when it is everywhere.
        "FogVolume" => {
            let size = vector(tree, h, "size").unwrap_or(Vec3::new(2.0, 2.0, 2.0));
            let half = size * 0.5;
            match tree.property(h, "shape") {
                Some(Variant::Int(4)) => {}
                Some(Variant::Int(0)) => {
                    let steps = (0..=32_u8).map(|i| f32::from(i) / 32.0 * std::f32::consts::TAU);
                    let points: Vec<(f32, f32)> = steps.map(|t| (t.cos(), t.sin())).collect();
                    let rings: [fn(f32, f32) -> Vec3; 3] = [
                        |c, s| Vec3::new(c, s, 0.0),
                        |c, s| Vec3::new(0.0, c, s),
                        |c, s| Vec3::new(c, 0.0, s),
                    ];
                    for ring in rings {
                        let place = |&(c, s): &(f32, f32)| {
                            let p = ring(c, s);
                            world.transform_point(Vec3::new(
                                p.x * half.x,
                                p.y * half.y,
                                p.z * half.z,
                            ))
                        };
                        let next = points.iter().skip(1);
                        lines.extend(points.iter().zip(next).map(|(a, b)| (place(a), place(b))));
                    }
                }
                _ => lines.extend(placed(&Figure::Box { half }, world)),
            }
        }
        // What it sees, as far as the first few units of it.
        "Camera3D" => {
            let camera = orbe_render3d::camera_of(tree, h, world);
            let at = camera.world.transform_point(Vec3::ZERO);
            let tall = camera.tall_on(WIDE);
            let far = number("far", 4000.0).clamp(0.01, 3.0);
            let half = tall.map_or(far * camera.high(WIDE), |tall| tall / 2.0);
            // The middle of its picture, which may not be straight ahead.
            let [aside, above] = camera.shift;
            let ahead = if tall.is_some() {
                ahead
            } else {
                ahead + x * aside + y * above
            };
            let corner = |a: f32, b: f32| x * (half * WIDE * a) + y * (half * b);
            let corners = [
                corner(-1.0, -1.0),
                corner(1.0, -1.0),
                corner(1.0, 1.0),
                corner(-1.0, 1.0),
            ];
            for (&a, &b) in corners.iter().zip(corners.iter().cycle().skip(1)) {
                let end = at + ahead * far;
                lines.push((end + a, end + b));
                if tall.is_some() {
                    lines.push((at + a, at + b));
                    lines.push((at + a, end + a));
                } else {
                    lines.push((at, end + a));
                }
            }
            // Which way is up.
            let top = at + ahead * far + y * half;
            let tip = top + y * (half * 0.3);
            lines.push((top - x * (half * 0.3), tip));
            lines.push((top + x * (half * 0.3), tip));
        }
        "DirectionalLight3D" => {
            let tip = at + ahead * 1.5;
            lines.push((at, tip));
            for side in [x, -x, y, -y] {
                lines.push((tip, tip + (side - ahead) * 0.2));
            }
        }
        _ => {}
    }
    lines.retain(|(a, b)| a.is_finite() && b.is_finite());
    lines
}

/// Whether `h` is the body the game gives a grid or a CSG solid. The solid itself is seen, and its
/// faces may be thousands.
fn made_for_a_solid(tree: &SceneTree, h: Handle<Node>) -> bool {
    let parent = tree.node(h).and_then(Node::parent);
    let kind = parent.and_then(|p| tree.node(p)).map_or("", Node::kind);
    (kind == orbe_tiles::grid::KIND || kind.starts_with("CSG"))
        && matches!(tree.property(h, "shape"), Some(Variant::Str(s)) if s == "concave")
}

/// The guides of every node that is shown.
pub fn guides(tree: &SceneTree) -> Vec<Guide> {
    let mut out = Vec::new();
    let mut room = MAX_LINES;
    let mut next = vec![tree.root()];
    while let Some(h) = next.pop() {
        let Some(node) = tree.node(h) else { continue };
        if !flag(tree, h, "visible", true) {
            continue;
        }
        next.extend(node.children().iter().rev());
        let kind = node.kind();
        let mut owner = h;
        let look = if is_shape(kind) {
            let parent = node.parent().filter(|p| {
                let kind = tree.node(*p).map(Node::kind);
                kind.is_some_and(has_shapes)
            });
            owner = parent.unwrap_or(h);
            Looks::Lines {
                lines: placed(&figure(tree, h), world_transform(tree, h)),
                active: parent.is_some() && !flag(tree, h, "disabled", false),
            }
        } else if made_for_a_solid(tree, h) {
            continue;
        } else if has_shapes(kind) && sources(tree, h).first() == Some(&h) {
            Looks::Lines {
                lines: placed(&figure(tree, h), world_transform(tree, h)),
                active: true,
            }
        } else if let Some(figure) = around(tree, h, kind) {
            Looks::Lines {
                lines: placed(&figure, world_transform(tree, h)),
                active: true,
            }
        } else if kind == orbe_land::WATER {
            // All the room it takes, from its surface down.
            let water = orbe_land::Water::of(tree, h);
            let half = Vec3::new(water.size.x, water.depth, water.size.y) * 0.5;
            let down = Mat4::from_translation(Vec3::new(0.0, -half.y, 0.0));
            Looks::Lines {
                lines: placed(&Figure::Box { half }, world_transform(tree, h) * down),
                active: true,
            }
        } else if kind == "Path3D" {
            Looks::Lines {
                lines: way(tree, h),
                active: true,
            }
        } else if kind == crate::vehicle::WHEEL {
            let parent = node.parent().and_then(|p| tree.node(p)).map(Node::kind);
            Looks::Lines {
                lines: crate::vehicle::lines(tree, h),
                active: parent == Some(crate::vehicle::BODY),
            }
        } else if matches!(kind, "RayCast3D" | "ShapeCast3D") {
            let world = world_transform(tree, h);
            let target = vector(tree, h, "target_position").unwrap_or(-Vec3::Y);
            let from = world.transform_point(Vec3::ZERO);
            let way = world.transform_vector(target);
            let mut lines = vec![(from, from + way)];
            if kind == "ShapeCast3D" {
                lines.extend(placed(&figure(tree, h), world));
                lines.extend(placed(
                    &figure(tree, h),
                    Mat4::from_translation(way) * world,
                ));
            }
            lines.retain(|(a, b)| a.is_finite() && b.is_finite());
            Looks::Lines {
                lines,
                active: flag(tree, h, "enabled", true),
            }
        } else if has_sign(kind) {
            Looks::Sign {
                at: world_transform(tree, h).transform_point(Vec3::ZERO),
                kind: kind.to_string(),
                reach: reach(tree, h, kind),
            }
        } else {
            continue;
        };
        if let Looks::Lines { lines, .. } = &look {
            if lines.len() > room {
                continue;
            }
            room -= lines.len();
        }
        out.push(Guide {
            node: h,
            owner,
            look,
        });
        if out.len() >= MAX_GUIDES {
            break;
        }
    }
    out
}

/// The guides of what keeps hair and tails out of the bodies, drawn where the bones are.
pub fn guards(tree: &SceneTree, models: &Models) -> Vec<Guide> {
    let guard = |(h, world): (Handle<Node>, Mat4)| {
        let kind = tree.node(h)?.kind();
        let number = |key: &str, or: f32| match tree.property(h, key) {
            Some(Variant::Float(v)) => *v as f32,
            Some(Variant::Int(v)) => *v as f32,
            _ => or,
        };
        let radius = number("radius", 0.1).max(0.0);
        let figure = if kind.contains("Sphere") {
            Figure::Sphere { radius }
        } else if kind.contains("Capsule") {
            let half = (number("height", 0.5) / 2.0 - radius).max(0.0);
            Figure::Capsule { radius, half }
        } else {
            let half = Vec3::new(0.3, 0.0, 0.3);
            Figure::Box { half }
        };
        Some(Guide {
            node: h,
            owner: h,
            look: Looks::Sign {
                at: world.transform_point(Vec3::ZERO),
                kind: kind.to_string(),
                reach: placed(&figure, world),
            },
        })
    };
    let all = orbe_render3d::guards(tree, models);
    all.into_iter().filter_map(guard).take(MAX_GUIDES).collect()
}

/// The ends of all the lines of `guides`, to put the camera where they are seen.
pub fn points(guides: &[Guide]) -> Vec<Vec3> {
    let lines = guides.iter().filter_map(|g| match &g.look {
        Looks::Lines { lines, .. } => Some(lines),
        Looks::Sign { .. } => None,
    });
    lines.flatten().flat_map(|(a, b)| [*a, *b]).collect()
}

/// The guides a running game shows: those of the bodies and areas it draws nothing for, so that a
/// scene made of bodies is not an empty picture.
pub fn bare(tree: &SceneTree) -> Vec<Guide> {
    let drawn = |h: Handle<Node>| {
        let mut all = tree.subtree(h).into_iter();
        all.any(|n| {
            tree.node(n).is_some_and(|n| {
                let kind = n.kind();
                kind.starts_with("CSG")
                    || matches!(
                        kind,
                        "MeshInstance3D"
                            | "SoftBody3D"
                            | "MultiMeshInstance3D"
                            | "GridMap"
                            | "Terrain3D"
                            | "Scatter3D"
                            | "Water3D"
                            | "Sprite3D"
                            | "AnimatedSprite3D"
                            | "Label3D"
                    )
            })
        })
    };
    let mut all = guides(tree);
    all.retain(|g| {
        let kind = tree.node(g.owner).map(Node::kind).unwrap_or_default();
        has_shapes(kind) && matches!(g.look, Looks::Lines { active: true, .. }) && !drawn(g.owner)
    });
    all
}

/// How far `p` is from the segment `a b`.
pub fn from_segment(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let long = ab.length_sq();
    let t = if long > 0.0 {
        ((p - a).dot(ab) / long).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + ab * t)).length()
}

/// The guide a click at `at` takes, in a picture `size` large with its corner at zero: the nearest
/// sign, and with `lines` the nearest line when there is none.
pub fn taken<'a>(
    guides: &'a [Guide],
    camera: &Camera3d,
    size: egui::Vec2,
    at: egui::Pos2,
    lines: bool,
) -> Option<&'a Guide> {
    let view = camera.view(size.x / size.y.max(1.0))?;
    let screen = |(u, v): (f32, f32)| egui::pos2(u * size.x, v * size.y);
    let best = |found: Vec<(f32, &'a Guide)>| {
        let nearest = found.into_iter().min_by(|a, b| a.0.total_cmp(&b.0));
        nearest.map(|(_, g)| g)
    };
    let mut signs = Vec::new();
    let mut near = Vec::new();
    for g in guides {
        match &g.look {
            Looks::Sign { at: place, .. } => {
                if let Some(p) = view.point(*place) {
                    let far = (screen(p) - at).length();
                    if far <= SIGN {
                        signs.push((far, g));
                    }
                }
            }
            Looks::Lines { lines: all, .. } if lines => {
                let far = all
                    .iter()
                    .filter_map(|(a, b)| view.segment(*a, *b))
                    .map(|[a, b]| from_segment(at, screen(a), screen(b)))
                    .fold(f32::MAX, f32::min);
                if far <= NEAR {
                    near.push((far, g));
                }
            }
            Looks::Lines { .. } => {}
        }
    }
    best(signs).or_else(|| best(near))
}

/// The nodes whose sign is inside `area`, a rectangle of the picture whose sides go from 0 to 1,
/// and the bodies and shapes whose lines are mostly in it.
pub fn inside(
    guides: &[Guide],
    camera: &Camera3d,
    area: egui::Rect,
    aspect: f32,
) -> Vec<Handle<Node>> {
    let Some(view) = camera.view(aspect) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for g in guides {
        let (node, taken) = match &g.look {
            Looks::Sign { at, .. } => {
                let at = view.point(*at);
                (g.node, at.is_some_and(|p| area.contains(p.into())))
            }
            Looks::Lines { lines, .. } => {
                let ends = lines.iter().flat_map(|(a, b)| [*a, *b]);
                let points: Option<Vec<_>> = ends.map(|p| view.point(p)).collect();
                let taken = points.is_some_and(|all| crate::view3d::mostly_in(area, all));
                (g.owner, taken)
            }
        };
        if taken && !found.contains(&node) {
            found.push(node);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_body_of_a_grid_is_not_drawn_over_it() {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let grid = t.add_child(t.root(), "Map", "GridMap").unwrap();
        let body = t.add_child(grid, "CSGSolid", "StaticBody3D").unwrap();
        let faces = [Vec3::X, Vec3::Y, Vec3::Z].map(Variant::Vec3).to_vec();
        t.set_property(body, "shape", Variant::Str("concave".into()))
            .unwrap();
        t.set_property(body, "faces", Variant::Array(faces))
            .unwrap();
        assert!(guides(&t).is_empty());
        assert!(bare(&t).is_empty());
        t.reparent(body, t.root()).unwrap();
        assert_eq!(bare(&t).len(), 1);
    }

    fn scene() -> (SceneTree, [Handle<Node>; 5]) {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let root = t.root();
        let body = t.add_child(root, "Body", "RigidBody3D").unwrap();
        let shape = t.add_child(body, "Shape", "CollisionShape3D").unwrap();
        t.set_property(body, "position", Variant::Vec3(Vec3::Y * 2.0))
            .unwrap();
        let alone = t.add_child(root, "Alone", "StaticBody3D").unwrap();
        let ray = t.add_child(root, "Ray", "RayCast3D").unwrap();
        t.set_property(ray, "enabled", Variant::Bool(false))
            .unwrap();
        let camera = t.add_child(root, "Camera", "Camera3D").unwrap();
        t.set_property(camera, "position", Variant::Vec3(Vec3::X * 3.0))
            .unwrap();
        (t, [body, shape, alone, ray, camera])
    }

    #[test]
    fn what_draws_nothing_has_a_guide() {
        let (mut t, [body, shape, alone, ray, camera]) = scene();
        let all = guides(&t);
        let of = |h: Handle<Node>| all.iter().find(|g| g.node == h);
        assert_eq!(all.len(), 4);
        // The body is shown by its shape, which stands where the body does.
        assert!(of(body).is_none());
        let g = of(shape).unwrap();
        assert_eq!(g.owner, body);
        let Looks::Lines { lines, active } = &g.look else {
            panic!("no lines");
        };
        assert!(*active && lines.len() == 12);
        assert!(lines.iter().all(|(a, _)| (a.y - 2.0).abs() == 0.5));
        assert_eq!(of(alone).unwrap().owner, alone);
        assert!(matches!(&of(ray).unwrap().look,
            Looks::Lines { lines, active: false } if lines == &[(Vec3::ZERO, -Vec3::Y)]));
        assert!(
            matches!(&of(camera).unwrap().look, Looks::Sign { at, .. } if *at == Vec3::X * 3.0)
        );
        // What is hidden has none, nor has what is in it.
        t.set_property(body, "visible", Variant::Bool(false))
            .unwrap();
        assert_eq!(guides(&t).len(), 3);
    }

    #[test]
    fn a_running_game_shows_the_bodies_it_draws_nothing_for() {
        let (mut t, [body, shape, alone, ..]) = scene();
        let shown =
            |t: &SceneTree| -> Vec<Handle<Node>> { bare(t).iter().map(|g| g.node).collect() };
        assert_eq!(shown(&t), [shape, alone]);
        t.add_child(body, "Look", "MeshInstance3D").unwrap();
        assert_eq!(shown(&t), [alone]);
    }

    #[test]
    fn a_click_takes_the_sign_before_the_line_and_nothing_far_from_both() {
        let (t, [_, shape, _, _, camera]) = scene();
        let all = guides(&t);
        let eye = Camera3d {
            world: Mat4::from_translation(Vec3::new(0.0, 0.0, 10.0)),
            ..Camera3d::default()
        };
        let size = egui::vec2(800.0, 600.0);
        let at = |p: Vec3| {
            let (u, v) = eye.project(p, 800.0 / 600.0).unwrap();
            egui::pos2(u * 800.0, v * 600.0)
        };
        let take = |p: egui::Pos2, lines| taken(&all, &eye, size, p, lines).map(|g| g.node);
        assert_eq!(take(at(Vec3::X * 3.0), false), Some(camera));
        let edge = at(Vec3::new(0.0, 2.5, 0.5));
        assert_eq!(take(edge, true), Some(shape));
        assert_eq!(take(edge, false), None);
        assert_eq!(take(egui::pos2(5.0, 5.0), true), None);
    }

    #[test]
    fn a_probe_shows_its_room_and_where_it_looks_from() {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let root = t.root();
        let probe = t.add_child(root, "Probe", "ReflectionProbe").unwrap();
        let lines = reach(&t, probe, "ReflectionProbe");
        assert_eq!(lines.len(), 12);
        assert!(lines.iter().all(|(a, _)| (a.x.abs() - 10.0).abs() < 1e-4));
        let up = Variant::Vec3(Vec3::Y * 2.0);
        t.set_property(probe, "origin_offset", up).unwrap();
        assert_eq!(reach(&t, probe, "ReflectionProbe").len(), 15);
        assert!(matches!(&guides(&t)[0].look, Looks::Sign { .. }));
    }

    #[test]
    fn a_light_shows_how_far_it_reaches() {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let root = t.root();
        let bulb = t.add_child(root, "Bulb", "OmniLight3D").unwrap();
        t.set_property(bulb, "omni_range", Variant::Float(3.0))
            .unwrap();
        let lines = reach(&t, bulb, "OmniLight3D");
        assert_eq!(lines.len(), 96);
        assert!(lines.iter().all(|(a, _)| (a.length() - 3.0).abs() < 1e-4));
        let spot = t.add_child(root, "Spot", "SpotLight3D").unwrap();
        // A circle and four edges of the cone, all ending within the range.
        let lines = reach(&t, spot, "SpotLight3D");
        assert_eq!(lines.len(), 36);
        assert!(lines.iter().all(|(_, b)| b.length() <= 5.0 + 1e-4));
        let panel = t.add_child(root, "Panel", "AreaLight3D").unwrap();
        let lines = reach(&t, panel, "AreaLight3D");
        assert_eq!(lines.len(), 12);
        assert!(lines.iter().all(|(a, _)| a.x.abs() == 0.5 && a.z <= 0.0));
    }

    #[test]
    fn what_particles_meet_is_outlined() {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let root = t.root();
        let floor = t
            .add_child(root, "Floor", "GPUParticlesCollisionBox3D")
            .unwrap();
        t.add_child(root, "Pull", "GPUParticlesAttractorSphere3D")
            .unwrap();
        t.set_property(floor, "size", Variant::Vec3(Vec3::new(8.0, 2.0, 8.0)))
            .unwrap();
        let all = guides(&t);
        assert_eq!(all.len(), 2);
        let far = points(&all).iter().fold(0.0_f32, |m, p| m.max(p.x));
        assert!((far - 4.0).abs() < 1.0e-4, "{far}");
    }
}
