// SPDX-License-Identifier: MIT
//! Finding what is under a point of the picture: the editor's way to select a node by clicking.

use crate::draw::{build_with_nodes, local_transform_in, Camera, Shape};
use crate::texture::Textures;
use orbe_core::{Handle, Variant};
use orbe_math::{Transform2D, Vec2};
use orbe_scene::{Node, SceneTree};

/// Deepest chain of parents followed.
const MAX_DEPTH: usize = 4096;

/// How a picture of a scene is shown on screen, to know what is under a point of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    /// The picture's top left corner on screen.
    pub corner: Vec2,
    /// Pixels of the picture per point on screen.
    pub scale: f32,
    /// The camera the scene is drawn through.
    pub camera: Option<Camera>,
    /// The picture's width and height in pixels.
    pub size: (u32, u32),
}

impl Shown {
    /// The pixel of the picture and the point of the scene under a point of the screen.
    pub fn under(&self, screen: Vec2) -> (Vec2, Vec2) {
        let x = (screen.x - self.corner.x) * self.scale;
        let y = (screen.y - self.corner.y) * self.scale;
        let pixel = Vec2::new(x, y);
        let (w, h) = self.size;
        (pixel, image_to_world(self.camera, w, h, pixel))
    }

    /// The part of the scene the picture shows, from its least to its greatest corner.
    pub fn seen(&self) -> (Vec2, Vec2) {
        let (w, h) = self.size;
        let at = |x, y| image_to_world(self.camera, w, h, Vec2::new(x, y));
        let (a, b) = (at(0.0, 0.0), at(w as f32, h as f32));
        (
            Vec2::new(a.x.min(b.x), a.y.min(b.y)),
            Vec2::new(a.x.max(b.x), a.y.max(b.y)),
        )
    }
}

/// The world point shown at `point`, a position in an image of `width` x `height` pixels drawn
/// with `camera` (`None`: the world's origin is the image's top-left corner at scale one).
pub fn image_to_world(camera: Option<Camera>, width: u32, height: u32, point: Vec2) -> Vec2 {
    match camera {
        Some(c) if c.zoom.x != 0.0 && c.zoom.y != 0.0 => Vec2::new(
            (point.x - width as f32 / 2.0) / c.zoom.x + c.center.x,
            (point.y - height as f32 / 2.0) / c.zoom.y + c.center.y,
        ),
        _ => point,
    }
}

/// Where the world point `point` is in the image: the inverse of [`image_to_world`].
pub fn world_to_image(camera: Option<Camera>, width: u32, height: u32, point: Vec2) -> Vec2 {
    match camera {
        Some(c) => Vec2::new(
            (point.x - c.center.x) * c.zoom.x + width as f32 / 2.0,
            (point.y - c.center.y) * c.zoom.y + height as f32 / 2.0,
        ),
        None => point,
    }
}

/// The transform from the local space of `node`'s parent to the world: what a position is
/// measured in. The identity for the root.
pub fn parent_world(tree: &SceneTree, node: Handle<Node>) -> Transform2D {
    parent_world_in(tree, &orbe_ui::layout(tree), node)
}

fn parent_world_in(tree: &SceneTree, layout: &orbe_ui::Layout, node: Handle<Node>) -> Transform2D {
    let mut chain = Vec::new();
    let mut current = tree.node(node).and_then(Node::parent);
    while let Some(h) = current {
        if chain.len() >= MAX_DEPTH {
            break;
        }
        chain.push(h);
        current = tree.node(h).and_then(Node::parent);
    }
    chain
        .into_iter()
        .rev()
        .fold(Transform2D::IDENTITY, |world, h| {
            world.then(local_transform_in(tree, Some(layout), h))
        })
}

/// The transform from `node`'s own space to the world: its origin maps to where the node is.
pub fn world_transform(tree: &SceneTree, node: Handle<Node>) -> Transform2D {
    let layout = orbe_ui::layout(tree);
    parent_world_in(tree, &layout, node).then(local_transform_in(tree, Some(&layout), node))
}

/// What the editor draws for a node that draws nothing itself, so that a body or a camera can be
/// seen, clicked and moved even though the game never shows it.
#[derive(Clone, Debug, PartialEq)]
pub enum Guide {
    /// A box body: its four corners in the world, clockwise from the top-left.
    Box([Vec2; 4]),
    /// A circle body: its centre in the world and its radius in world units.
    Circle {
        /// Where its centre is.
        center: Vec2,
        /// How far it reaches, in world units.
        radius: f32,
    },
    /// A camera: the point it looks at.
    Camera(Vec2),
}

/// Half the side of the square a camera is clicked and outlined by, in world units.
const CAMERA_REACH: f32 = 16.0;

/// Largest size or radius a guide is drawn at.
const MAX_GUIDE: f32 = 1.0e6;

fn number(tree: &SceneTree, node: Handle<Node>, key: &str) -> Option<f32> {
    match tree.property(node, key)? {
        Variant::Float(f) if f.is_finite() => Some(*f as f32),
        Variant::Int(i) => Some(*i as f32),
        _ => None,
    }
}

fn vector(tree: &SceneTree, node: Handle<Node>, key: &str) -> Option<Vec2> {
    match tree.property(node, key)? {
        Variant::Vec2(v) if v.is_finite() => Some(*v),
        other => number(tree, node, key)
            .filter(|_| matches!(other, Variant::Float(_) | Variant::Int(_)))
            .map(|n| Vec2::new(n, n)),
    }
}

/// The guide of `node`: bodies as the physics sees them, cameras as a point. `None` for every
/// other kind and for a node whose numbers are not finite.
pub fn guide(tree: &SceneTree, node: Handle<Node>) -> Option<Guide> {
    let kind = tree.node(node)?.kind();
    let world = world_transform(tree, node);
    let centre = world.apply(Vec2::ZERO);
    if !centre.is_finite() {
        return None;
    }
    match kind {
        "Camera2D" => Some(Guide::Camera(centre)),
        "RigidBody2D" | "StaticBody2D" | "Area2D" => {
            let circle =
                matches!(tree.property(node, "shape"), Some(Variant::Str(s)) if s == "circle");
            if circle {
                let radius = number(tree, node, "radius")
                    .unwrap_or(16.0)
                    .clamp(0.0, MAX_GUIDE);
                let reach = world.apply_vector(Vec2::new(radius, 0.0));
                let radius = (reach.x * reach.x + reach.y * reach.y).sqrt();
                radius.is_finite().then_some(Guide::Circle {
                    center: centre,
                    radius,
                })
            } else {
                let size = vector(tree, node, "size").unwrap_or(Vec2::new(32.0, 32.0));
                let half = Vec2::new(
                    (size.x / 2.0).abs().min(MAX_GUIDE),
                    (size.y / 2.0).abs().min(MAX_GUIDE),
                );
                let corners = [
                    world.apply(Vec2::new(-half.x, -half.y)),
                    world.apply(Vec2::new(half.x, -half.y)),
                    world.apply(Vec2::new(half.x, half.y)),
                    world.apply(Vec2::new(-half.x, half.y)),
                ];
                corners
                    .iter()
                    .all(|c| c.is_finite())
                    .then_some(Guide::Box(corners))
            }
        }
        _ => None,
    }
}

/// The guides of every node, in painting order.
pub fn guides(tree: &SceneTree) -> Vec<(Handle<Node>, Guide)> {
    tree.subtree(tree.root())
        .into_iter()
        .filter(|h| orbe_ui::is_shown(tree, *h))
        .filter_map(|h| guide(tree, h).map(|g| (h, g)))
        .collect()
}

impl Guide {
    /// The four corners the editor selects it by.
    pub fn corners(&self) -> Vec<Vec2> {
        match self {
            Guide::Box(corners) => corners.to_vec(),
            Guide::Circle { center, radius } => square(*center, *radius),
            Guide::Camera(at) => square(*at, CAMERA_REACH),
        }
    }

    fn contains(&self, p: Vec2) -> bool {
        match self {
            Guide::Box(corners) => inside_polygon(p, corners),
            Guide::Circle { center, radius } => {
                let (dx, dy) = (p.x - center.x, p.y - center.y);
                dx * dx + dy * dy <= radius * radius
            }
            Guide::Camera(at) => {
                (p.x - at.x).abs() <= CAMERA_REACH && (p.y - at.y).abs() <= CAMERA_REACH
            }
        }
    }
}

fn square(center: Vec2, reach: f32) -> Vec<Vec2> {
    vec![
        Vec2::new(center.x - reach, center.y - reach),
        Vec2::new(center.x + reach, center.y - reach),
        Vec2::new(center.x + reach, center.y + reach),
        Vec2::new(center.x - reach, center.y + reach),
    ]
}

/// The corners of what `node` draws, in world coordinates; a body or a camera, which draw
/// nothing, give the corners of their [`Guide`]; `None` for anything else.
pub fn outline(tree: &SceneTree, textures: &Textures, node: Handle<Node>) -> Option<Vec<Vec2>> {
    // A control is outlined by the box the interface gave it, not by one of its letters.
    if let Some(size) = orbe_ui::layout(tree).get(node).map(|p| p.size) {
        if size.x > 0.0 && size.y > 0.0 {
            let world = world_transform(tree, node);
            let corners: Vec<Vec2> = [
                Vec2::ZERO,
                Vec2::new(size.x, 0.0),
                size,
                Vec2::new(0.0, size.y),
            ]
            .into_iter()
            .map(|p| world.apply(p))
            .collect();
            return corners.iter().all(|p| p.is_finite()).then_some(corners);
        }
    }
    let (list, nodes) = build_with_nodes(tree, textures);
    let Some(item) = list
        .items
        .iter()
        .zip(nodes)
        .find(|(_, n)| *n == node)
        .map(|(item, _)| item)
    else {
        return guide(tree, node).map(|g| g.corners());
    };
    let local: Vec<Vec2> = match &item.shape {
        Shape::Rect(s) | Shape::Sprite { size: s, .. } => {
            vec![Vec2::ZERO, Vec2::new(s.x, 0.0), *s, Vec2::new(0.0, s.y)]
        }
        Shape::Polygon(points) => points.clone(),
    };
    let world: Vec<Vec2> = local.into_iter().map(|p| item.world.apply(p)).collect();
    world.iter().all(|p| p.is_finite()).then_some(world)
}

/// A distance in image pixels as a distance in the world.
pub fn image_delta_to_world(camera: Option<Camera>, delta: Vec2) -> Vec2 {
    match camera {
        Some(c) if c.zoom.x != 0.0 && c.zoom.y != 0.0 => {
            Vec2::new(delta.x / c.zoom.x, delta.y / c.zoom.y)
        }
        _ => delta,
    }
}

/// The camera the scene is drawn with, if it has one.
pub fn scene_camera(tree: &SceneTree, textures: &Textures) -> Option<Camera> {
    build_with_nodes(tree, textures).0.camera
}

/// The node drawn topmost at the world point `world`, or `None` when nothing is there.
pub fn pick(tree: &SceneTree, textures: &Textures, world: Vec2) -> Option<Handle<Node>> {
    if !world.is_finite() {
        return None;
    }
    let (list, nodes) = build_with_nodes(tree, textures);
    let drawn = list
        .items
        .iter()
        .zip(nodes)
        .rev()
        .find(|(item, _)| {
            let Some(inverse) = item.world.inverse() else {
                return false;
            };
            let local = inverse.apply(world);
            local.is_finite()
                && match &item.shape {
                    Shape::Rect(size) | Shape::Sprite { size, .. } => inside_rect(local, *size),
                    Shape::Polygon(points) => inside_polygon(local, points),
                }
        })
        .map(|(_, node)| node);
    drawn.or_else(|| {
        guides(tree)
            .into_iter()
            .rev()
            .find(|(_, g)| g.contains(world))
            .map(|(node, _)| node)
    })
}

fn inside_rect(p: Vec2, size: Vec2) -> bool {
    let (x0, x1) = (size.x.min(0.0), size.x.max(0.0));
    let (y0, y1) = (size.y.min(0.0), size.y.max(0.0));
    p.x >= x0 && p.x <= x1 && p.y >= y0 && p.y <= y1
}

/// Even-odd test.
fn inside_polygon(p: Vec2, points: &[Vec2]) -> bool {
    let mut inside = false;
    let Some(mut prev) = points.last().copied() else {
        return false;
    };
    for &cur in points {
        if (cur.y > p.y) != (prev.y > p.y) {
            let x = (prev.x - cur.x) * (p.y - cur.y) / (prev.y - cur.y) + cur.x;
            if p.x < x {
                inside = !inside;
            }
        }
        prev = cur;
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbe_core::Variant;

    #[test]
    fn a_control_in_a_container_is_outlined_by_its_box() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let list = t.add_child(root, "List", "VBoxContainer").unwrap();
        t.set_property(list, "size", Variant::Vec2(Vec2::new(200.0, 100.0)))
            .unwrap();
        let label = t.add_child(list, "Text", "Label").unwrap();
        t.set_property(label, "text", Variant::Str("Hi".into()))
            .unwrap();
        let corners = outline(&t, &Textures::default(), label).unwrap();
        assert_eq!(corners.len(), 4);
        assert_eq!(corners[1].x - corners[0].x, 200.0);
    }

    fn rect(tree: &mut SceneTree, name: &str, at: (f32, f32), size: f32) -> Handle<Node> {
        let root = tree.root();
        let h = tree.add_child(root, name, "ColorRect").unwrap();
        tree.set_property(h, "position", Variant::Vec2(Vec2::new(at.0, at.1)))
            .unwrap();
        tree.set_property(h, "size", Variant::Vec2(Vec2::new(size, size)))
            .unwrap();
        h
    }

    #[test]
    fn the_topmost_shape_under_the_point_wins() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let back = rect(&mut t, "Back", (0.0, 0.0), 100.0);
        let front = rect(&mut t, "Front", (50.0, 50.0), 100.0);
        let tex = Textures::new();
        assert_eq!(pick(&t, &tex, Vec2::new(10.0, 10.0)), Some(back));
        assert_eq!(pick(&t, &tex, Vec2::new(75.0, 75.0)), Some(front));
        assert_eq!(pick(&t, &tex, Vec2::new(500.0, 5.0)), None);
        t.set_property(back, "z_index", Variant::Int(9)).unwrap();
        assert_eq!(pick(&t, &tex, Vec2::new(75.0, 75.0)), Some(back));
    }

    #[test]
    fn rotated_scaled_polygons_and_hidden_nodes() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let p = t.add_child(root, "P", "Polygon2D").unwrap();
        let tri: Vec<Variant> = [0.0, 0.0, 10.0, 0.0, 0.0, 10.0]
            .iter()
            .map(|f| Variant::Float(*f))
            .collect();
        t.set_property(p, "polygon", Variant::Array(tri)).unwrap();
        t.set_property(p, "scale", Variant::Vec2(Vec2::new(2.0, 2.0)))
            .unwrap();
        let tex = Textures::new();
        assert_eq!(pick(&t, &tex, Vec2::new(4.0, 4.0)), Some(p));
        assert_eq!(pick(&t, &tex, Vec2::new(18.0, 18.0)), None);
        t.set_property(p, "visible", Variant::Bool(false)).unwrap();
        assert_eq!(pick(&t, &tex, Vec2::new(4.0, 4.0)), None);
    }

    #[test]
    fn hostile_points_and_degenerate_transforms_find_nothing() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let r = rect(&mut t, "R", (0.0, 0.0), 10.0);
        t.set_property(r, "scale", Variant::Vec2(Vec2::new(0.0, 0.0)))
            .unwrap();
        let tex = Textures::new();
        assert_eq!(pick(&t, &tex, Vec2::new(1.0, 1.0)), None);
        assert_eq!(pick(&t, &tex, Vec2::new(f32::NAN, 0.0)), None);
        assert_eq!(pick(&t, &tex, Vec2::new(f32::INFINITY, 0.0)), None);
    }

    #[test]
    fn a_position_is_measured_in_the_parents_space() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let a = t.add_child(root, "A", "Node2D").unwrap();
        t.set_property(a, "position", Variant::Vec2(Vec2::new(10.0, 0.0)))
            .unwrap();
        t.set_property(a, "scale", Variant::Vec2(Vec2::new(2.0, 2.0)))
            .unwrap();
        let b = t.add_child(a, "B", "ColorRect").unwrap();
        t.set_property(b, "size", Variant::Vec2(Vec2::new(4.0, 4.0)))
            .unwrap();
        assert_eq!(parent_world(&t, root), Transform2D::IDENTITY);
        assert_eq!(
            parent_world(&t, b).apply(Vec2::new(1.0, 1.0)),
            Vec2::new(12.0, 2.0)
        );
        let corners = outline(&t, &Textures::new(), b).unwrap();
        assert_eq!(corners.len(), 4);
        assert_eq!(corners[0], Vec2::new(10.0, 0.0));
        assert_eq!(corners[2], Vec2::new(18.0, 8.0));
        assert!(outline(&t, &Textures::new(), a).is_none());
    }

    fn body(tree: &mut SceneTree, kind: &str, at: (f32, f32)) -> Handle<Node> {
        let root = tree.root();
        let name = format!("Body{}", tree.subtree(root).len());
        let h = tree.add_child(root, &name, kind).unwrap();
        tree.set_property(h, "position", Variant::Vec2(Vec2::new(at.0, at.1)))
            .unwrap();
        h
    }

    #[test]
    fn bodies_and_cameras_are_seen_picked_and_outlined_though_they_draw_nothing() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let boxed = body(&mut t, "RigidBody2D", (100.0, 100.0));
        t.set_property(boxed, "size", Variant::Vec2(Vec2::new(40.0, 20.0)))
            .unwrap();
        let ball = body(&mut t, "StaticBody2D", (300.0, 100.0));
        t.set_property(ball, "shape", Variant::Str("circle".into()))
            .unwrap();
        t.set_property(ball, "radius", Variant::Float(10.0))
            .unwrap();
        let cam = body(&mut t, "Camera2D", (0.0, 0.0));
        let tex = Textures::new();
        assert_eq!(guides(&t).len(), 3);
        // A box is centred on its position, as the physics has it.
        assert_eq!(pick(&t, &tex, Vec2::new(119.0, 109.0)), Some(boxed));
        assert_eq!(pick(&t, &tex, Vec2::new(121.0, 100.0)), None);
        assert_eq!(pick(&t, &tex, Vec2::new(300.0, 109.0)), Some(ball));
        assert_eq!(pick(&t, &tex, Vec2::new(312.0, 100.0)), None);
        assert_eq!(pick(&t, &tex, Vec2::new(5.0, -5.0)), Some(cam));
        let corners = outline(&t, &tex, boxed).unwrap();
        assert_eq!(corners[0], Vec2::new(80.0, 90.0));
        assert_eq!(corners[2], Vec2::new(120.0, 110.0));
        let corners = outline(&t, &tex, ball).unwrap();
        assert_eq!(
            (corners[0], corners[2]),
            (Vec2::new(290.0, 90.0), Vec2::new(310.0, 110.0))
        );
        // What is drawn is picked before the guides behind it.
        let root = t.root();
        let sprite = t.add_child(root, "Cover", "ColorRect").unwrap();
        t.set_property(sprite, "size", Variant::Vec2(Vec2::new(500.0, 500.0)))
            .unwrap();
        assert_eq!(pick(&t, &tex, Vec2::new(100.0, 100.0)), Some(sprite));
    }

    #[test]
    fn hostile_body_numbers_stay_finite_and_hidden_ones_are_left_out() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let b = body(&mut t, "RigidBody2D", (0.0, 0.0));
        t.set_property(b, "size", Variant::Vec2(Vec2::new(f32::NAN, 1.0)))
            .unwrap();
        assert_eq!(guide(&t, b).map(|g| g.corners().len()), Some(4));
        t.set_property(b, "position", Variant::Vec2(Vec2::new(f32::INFINITY, 0.0)))
            .unwrap();
        // A position that is not a number counts as the origin, as everywhere else.
        let finite = guide(&t, b).map(|g| g.corners().iter().all(|c| c.is_finite()));
        assert_eq!(finite, Some(true));
        t.set_property(b, "position", Variant::Vec2(Vec2::ZERO))
            .unwrap();
        t.set_property(b, "size", Variant::Float(f64::MAX)).unwrap();
        assert!(guide(&t, b).is_some());
        t.set_property(b, "visible", Variant::Bool(false)).unwrap();
        assert!(guides(&t).is_empty());
        assert_eq!(pick(&t, &Textures::new(), Vec2::ZERO), None);
    }

    #[test]
    fn world_and_image_points_are_inverse() {
        let cam = Camera {
            center: Vec2::new(3.0, -4.0),
            zoom: Vec2::new(2.0, 4.0),
        };
        let p = Vec2::new(7.0, 9.0);
        let image = world_to_image(Some(cam), 200, 100, p);
        assert_eq!(image_to_world(Some(cam), 200, 100, image), p);
        assert_eq!(world_to_image(None, 200, 100, p), p);
    }

    #[test]
    fn image_points_follow_the_camera() {
        assert_eq!(
            image_to_world(None, 100, 100, Vec2::new(5.0, 6.0)),
            Vec2::new(5.0, 6.0)
        );
        let cam = Camera {
            center: Vec2::new(10.0, 20.0),
            zoom: Vec2::new(2.0, 2.0),
        };
        assert_eq!(
            image_to_world(Some(cam), 100, 80, Vec2::new(50.0, 40.0)),
            Vec2::new(10.0, 20.0)
        );
        assert_eq!(
            image_to_world(Some(cam), 100, 80, Vec2::new(60.0, 40.0)),
            Vec2::new(15.0, 20.0)
        );
        assert_eq!(
            image_delta_to_world(Some(cam), Vec2::new(10.0, 4.0)),
            Vec2::new(5.0, 2.0)
        );
        let flat = Camera {
            center: Vec2::ZERO,
            zoom: Vec2::new(0.0, 0.0),
        };
        assert_eq!(
            image_to_world(Some(flat), 10, 10, Vec2::new(3.0, 3.0)),
            Vec2::new(3.0, 3.0)
        );
    }

    #[test]
    fn the_world_transform_puts_the_origin_where_the_node_is() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        t.set_property(root, "position", Variant::Vec2(Vec2::new(10.0, 0.0)))
            .unwrap();
        t.set_property(root, "scale", Variant::Vec2(Vec2::new(2.0, 2.0)))
            .unwrap();
        let child = rect(&mut t, "Child", (5.0, 3.0), 10.0);
        let at = world_transform(&t, child).apply(Vec2::ZERO);
        assert_eq!(at, Vec2::new(20.0, 6.0));
    }
}
