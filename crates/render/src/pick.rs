// SPDX-License-Identifier: MIT
//! Finding what is under a point of the picture: the editor's way to select a node by clicking.

use crate::draw::{build_with_nodes, local_transform, Camera, Shape};
use crate::texture::Textures;
use orbe_core::Handle;
use orbe_math::{Transform2D, Vec2};
use orbe_scene::{Node, SceneTree};

/// Deepest chain of parents followed.
const MAX_DEPTH: usize = 4096;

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
            world.then(local_transform(tree, h))
        })
}

/// The transform from `node`'s own space to the world: its origin maps to where the node is.
pub fn world_transform(tree: &SceneTree, node: Handle<Node>) -> Transform2D {
    parent_world(tree, node).then(local_transform(tree, node))
}

/// The corners of what `node` draws, in world coordinates, or `None` when it draws nothing.
pub fn outline(tree: &SceneTree, textures: &Textures, node: Handle<Node>) -> Option<Vec<Vec2>> {
    let (list, nodes) = build_with_nodes(tree, textures);
    let item = list
        .items
        .iter()
        .zip(nodes)
        .find(|(_, n)| *n == node)
        .map(|(item, _)| item)?;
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
    list.items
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
        .map(|(_, node)| node)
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
