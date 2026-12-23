// SPDX-License-Identifier: MIT
//! What the 3D view draws for the nodes that have no picture of their own: the shapes of bodies
//! and areas, rays, and the places of joints, cameras and lights.

use orbe_collision::flag;
use orbe_collision::space::{
    figure, has_shapes, is_shape, sources, vector, world_transform, Figure,
};
use orbe_core::Handle;
use orbe_math::{Mat4, Vec3};
use orbe_render3d::Camera3d;
use orbe_scene::{Node, SceneTree};

/// Most nodes that get a guide, and most lines all of them have together.
const MAX_GUIDES: usize = 4096;
const MAX_LINES: usize = 60_000;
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
    /// The sign of a node of `kind`.
    Sign { at: Vec3, kind: String },
}

fn placed(figure: &Figure, by: Mat4) -> Vec<(Vec3, Vec3)> {
    let at = |p: Vec3| by.transform_point(p);
    let lines = figure.lines().into_iter().map(|(a, b)| (at(a), at(b)));
    lines
        .filter(|(a, b)| a.is_finite() && b.is_finite())
        .collect()
}

fn has_sign(kind: &str) -> bool {
    kind == "Camera3D" || kind.ends_with("Light3D") || kind.ends_with("Joint3D")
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
        } else if has_shapes(kind) && sources(tree, h).first() == Some(&h) {
            Looks::Lines {
                lines: placed(&figure(tree, h), world_transform(tree, h)),
                active: true,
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
        all.any(|n| tree.node(n).is_some_and(|n| n.kind() == "MeshInstance3D"))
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

#[cfg(test)]
mod tests {
    use super::*;
    use orbe_core::Variant;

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
}
