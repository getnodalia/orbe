// SPDX-License-Identifier: MIT
//! Finding what is under a point of the picture: the editor's way to select a node by clicking.

use crate::draw::{build_with_nodes, local_transform_in, Camera, Shape};
use crate::texture::Textures;
use orbe_collision as collision;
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

    /// The point of the screen where one of the scene is shown.
    pub fn on_screen(&self, world: Vec2) -> Vec2 {
        let (w, h) = self.size;
        let at = world_to_image(self.camera, w, h, world);
        Vec2::new(
            at.x / self.scale + self.corner.x,
            at.y / self.scale + self.corner.y,
        )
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
        Some(c) if c.zoom.x != 0.0 && c.zoom.y != 0.0 => {
            let eye = c.eye(width, height);
            Vec2::new(
                (point.x - width as f32 / 2.0) / c.zoom.x + eye.x,
                (point.y - height as f32 / 2.0) / c.zoom.y + eye.y,
            )
        }
        _ => point,
    }
}

/// Where the world point `point` is in the image: the inverse of [`image_to_world`].
pub fn world_to_image(camera: Option<Camera>, width: u32, height: u32, point: Vec2) -> Vec2 {
    match camera {
        Some(c) => {
            let eye = c.eye(width, height);
            Vec2::new(
                (point.x - eye.x) * c.zoom.x + width as f32 / 2.0,
                (point.y - eye.y) * c.zoom.y + height as f32 / 2.0,
            )
        }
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
            after(tree, layout, world, h)
        })
}

/// `world` then the node's own transform; a canvas layer leaves its parents behind.
fn after(
    tree: &SceneTree,
    layout: &orbe_ui::Layout,
    world: Transform2D,
    h: Handle<Node>,
) -> Transform2D {
    let own = local_transform_in(tree, Some(layout), h);
    if tree
        .node(h)
        .is_some_and(|n| orbe_ui::is_canvas_layer(n.kind()))
    {
        own
    } else {
        world.then(own)
    }
}

/// The transform from `node`'s own space to the world: its origin maps to where the node is.
pub fn world_transform(tree: &SceneTree, node: Handle<Node>) -> Transform2D {
    let layout = orbe_ui::layout(tree);
    after(tree, &layout, parent_world_in(tree, &layout, node), node)
}

/// What the editor draws for a node that draws nothing itself, so that a body, a joint or a camera
/// can be seen, clicked and moved even though the game never shows it. All of it is in the world.
#[derive(Clone, Debug, PartialEq)]
pub enum Guide {
    /// The outline of a collision shape, or of a body or area with a shape of its own.
    Shape {
        /// Its lines and whether each closes on itself. Empty for a body whose shapes are nodes
        /// of their own, which are drawn as theirs.
        lines: Vec<(Vec<Vec2>, bool)>,
        /// The corners of the box around it, turned as the node is.
        corners: [Vec2; 4],
        /// Whether it counts: a disabled shape does not.
        active: bool,
    },
    /// Where a ray, or a shape that is cast, looks: its lines and the box around them.
    Ray {
        /// The way it looks and what it moves.
        lines: Vec<(Vec<Vec2>, bool)>,
        /// The corners of the box around it.
        corners: [Vec2; 4],
        /// Whether it is enabled.
        active: bool,
    },
    /// A point with a sign: a camera, a joint.
    Mark {
        /// Where it is.
        at: Vec2,
        /// How far a joint reaches, if it has a length.
        lines: Vec<(Vec<Vec2>, bool)>,
    },
}

/// Half the side of the square a mark is clicked and outlined by, in world units.
const MARK_REACH: f32 = 16.0;

/// How near a bare line is clicked, in world units.
const LINE_REACH: f32 = 6.0;

/// Farthest from the scene's origin a guide is drawn.
const MAX_GUIDE: f32 = 1.0e7;

type Lines = Vec<(Vec<Vec2>, bool)>;

fn moved(lines: &Lines, by: Transform2D) -> Lines {
    lines
        .iter()
        .map(|(p, closed)| (p.iter().map(|p| by.apply(*p)).collect(), *closed))
        .collect()
}

/// The corners of the box around `lines`, which are in a node's own space, at least `least` on
/// each side; as `world` moves them.
fn corners_around(lines: &Lines, least: f32, world: Transform2D) -> [Vec2; 4] {
    let mut low = Vec2::new(f32::INFINITY, f32::INFINITY);
    let mut high = -low;
    for p in lines.iter().flat_map(|(p, _)| p) {
        low = Vec2::new(low.x.min(p.x), low.y.min(p.y));
        high = Vec2::new(high.x.max(p.x), high.y.max(p.y));
    }
    if !(low.is_finite() && high.is_finite()) {
        (low, high) = (Vec2::ZERO, Vec2::ZERO);
    }
    let grow = |low: f32, high: f32| ((least - (high - low)) * 0.5).max(0.0);
    let by = Vec2::new(grow(low.x, high.x), grow(low.y, high.y));
    let (low, high) = (low - by, high + by);
    [
        world.apply(low),
        world.apply(Vec2::new(high.x, low.y)),
        world.apply(high),
        world.apply(Vec2::new(low.x, high.y)),
    ]
}

fn drawable(lines: &Lines) -> bool {
    lines
        .iter()
        .flat_map(|(p, _)| p)
        .all(|p| p.x.abs() <= MAX_GUIDE && p.y.abs() <= MAX_GUIDE)
}

/// Whether the shapes of the body or area `node` are nodes of their own.
fn shaped_by_children(tree: &SceneTree, node: Handle<Node>) -> bool {
    collision::sources(tree, node).first() != Some(&node)
}

/// The guide of `node`: shapes as the physics sees them, rays, joints and cameras. `None` for
/// every other kind and for a node that is nowhere.
pub fn guide(tree: &SceneTree, node: Handle<Node>) -> Option<Guide> {
    let kind = tree.node(node)?.kind();
    let world = world_transform(tree, node);
    let at = world.origin;
    if !at.is_finite() {
        return None;
    }
    let on = |key: &str, default: bool| collision::flag(tree, node, key, default);
    let guide = match kind {
        "Camera2D" | "PinJoint2D" => Guide::Mark {
            at,
            lines: Vec::new(),
        },
        "DirectionalLight2D" => Guide::Mark {
            at,
            lines: Vec::new(),
        },
        "PointLight2D" => {
            // The reach of a light without a picture; a picture has its own shape.
            let scale = collision::number(tree, node, "texture_scale").unwrap_or(1.0);
            let plain = !matches!(
                tree.property(node, "texture"),
                Some(Variant::Str(path)) if !path.is_empty()
            );
            let lines = if plain && scale > 0.0 {
                let radius = crate::lights::PLAIN_RADIUS * scale;
                let circle = (0..=32_u8)
                    .map(|i| {
                        let a = std::f32::consts::TAU * f32::from(i) / 32.0;
                        Vec2::new(radius * a.cos(), radius * a.sin())
                    })
                    .collect();
                vec![(circle, false)]
            } else {
                Vec::new()
            };
            Guide::Mark {
                at,
                lines: moved(&lines, world),
            }
        }
        "LightOccluder2D" => {
            let mut points = collision::points(tree, node, "polygon");
            points.extend(points.first().copied());
            let lines = vec![(points, false)];
            Guide::Shape {
                corners: corners_around(&lines, LINE_REACH * 2.0, world),
                lines: moved(&lines, world),
                active: true,
            }
        }
        "Path2D" => {
            let mut points = collision::points(tree, node, "points");
            if on("smooth", false) {
                points = orbe_math::smooth2(&points, on("closed", false));
            }
            if on("closed", false) {
                points.extend(points.first().copied());
            }
            if points.len() < 2 {
                return Some(Guide::Mark {
                    at,
                    lines: Vec::new(),
                });
            }
            let lines = vec![(points, false)];
            Guide::Ray {
                corners: corners_around(&lines, LINE_REACH * 2.0, world),
                lines: moved(&lines, world),
                active: true,
            }
        }
        "DampedSpringJoint2D" | "GrooveJoint2D" => {
            let length = collision::number(tree, node, "length").unwrap_or(50.0);
            let end = Vec2::new(0.0, length);
            let foot = Vec2::new(5.0, 0.0);
            let lines = vec![
                (vec![Vec2::ZERO, end], false),
                (vec![end - foot, end + foot], false),
            ];
            Guide::Mark {
                at,
                lines: moved(&lines, world),
            }
        }
        "RayCast2D" | "ShapeCast2D" => {
            let to =
                collision::vector(tree, node, "target_position").unwrap_or(Vec2::new(0.0, 50.0));
            let mut lines = vec![(vec![Vec2::ZERO, to], false)];
            if let Some(way) = to.normalized() {
                let back = to - way * 8.0;
                let side = Vec2::new(-way.y, way.x) * 5.0;
                lines.push((vec![back + side, to, back - side], false));
            }
            if kind == "ShapeCast2D" {
                let shape = collision::figure(tree, node).outline();
                let there = Transform2D::from_rotation_scale_origin(0.0, Vec2::ONE, to);
                lines.extend(moved(&shape, there));
                lines.extend(shape);
            }
            Guide::Ray {
                corners: corners_around(&lines, LINE_REACH * 2.0, world),
                lines: moved(&lines, world),
                active: on("enabled", true),
            }
        }
        _ if collision::is_shape(kind) => {
            let lines = collision::figure(tree, node).outline();
            Guide::Shape {
                corners: corners_around(&lines, LINE_REACH * 2.0, world),
                lines: moved(&lines, world),
                active: !on("disabled", false),
            }
        }
        _ if collision::has_shapes(kind) => {
            let parted = shaped_by_children(tree, node);
            let mut lines = Vec::new();
            for source in collision::sources(tree, node) {
                let shape = collision::figure(tree, source).outline();
                if source == node {
                    lines.extend(shape);
                } else {
                    lines.extend(moved(&shape, collision::local_transform(tree, source)));
                }
            }
            Guide::Shape {
                corners: corners_around(&lines, LINE_REACH * 2.0, world),
                lines: if parted {
                    Vec::new()
                } else {
                    moved(&lines, world)
                },
                active: true,
            }
        }
        _ => return None,
    };
    let fits = match &guide {
        Guide::Shape { lines, corners, .. } | Guide::Ray { lines, corners, .. } => {
            drawable(lines) && drawable(&vec![(corners.to_vec(), true)])
        }
        Guide::Mark { lines, .. } => drawable(lines),
    };
    // A shape that cannot be drawn still has a place to take the node by.
    let lines = Vec::new();
    Some(if fits {
        guide
    } else {
        Guide::Mark { at, lines }
    })
}

/// The guides of every node, in painting order.
pub fn guides(tree: &SceneTree) -> Vec<(Handle<Node>, Guide)> {
    tree.subtree(tree.root())
        .into_iter()
        .filter(|h| orbe_ui::is_shown(tree, *h))
        .filter_map(|h| guide(tree, h).map(|g| (h, g)))
        .collect()
}

/// The guides that stand for what a running game would not show: the shapes of the bodies and
/// areas with nothing drawn in them.
pub fn bare_guides(tree: &SceneTree, textures: &Textures) -> Vec<(Handle<Node>, Guide)> {
    let (_, drawn) = build_with_nodes(tree, textures);
    let mut covered = std::collections::HashSet::new();
    for mut h in drawn {
        while covered.insert(h) {
            match tree.node(h).and_then(Node::parent) {
                Some(parent) => h = parent,
                None => break,
            }
        }
    }
    guides(tree)
        .into_iter()
        .filter(|(h, g)| {
            let owner = tree
                .node(*h)
                .and_then(Node::parent)
                .filter(|_| tree.node(*h).is_some_and(|n| collision::is_shape(n.kind())));
            matches!(g, Guide::Shape { active: true, .. })
                && !covered.contains(&owner.unwrap_or(*h))
        })
        .collect()
}

impl Guide {
    /// The four corners the editor selects it by.
    pub fn corners(&self) -> Vec<Vec2> {
        match self {
            Guide::Shape { corners, .. } | Guide::Ray { corners, .. } => corners.to_vec(),
            Guide::Mark { at, .. } => square(*at, MARK_REACH),
        }
    }

    /// The lines it is drawn with.
    pub fn lines(&self) -> &[(Vec<Vec2>, bool)] {
        match self {
            Guide::Shape { lines, .. } | Guide::Ray { lines, .. } | Guide::Mark { lines, .. } => {
                lines
            }
        }
    }

    fn contains(&self, p: Vec2) -> bool {
        if let Guide::Mark { at, .. } = self {
            if (p.x - at.x).abs() <= MARK_REACH && (p.y - at.y).abs() <= MARK_REACH {
                return true;
            }
        }
        self.lines().iter().any(|(points, closed)| {
            if *closed {
                return inside_polygon(p, points);
            }
            points.windows(2).any(|s| match s {
                [a, b] => near_segment(p, *a, *b) <= LINE_REACH,
                _ => false,
            })
        })
    }
}

/// How far `p` is from the line between `a` and `b`.
fn near_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let along = b - a;
    let whole = along.dot(along);
    let t = if whole > 0.0 {
        ((p - a).dot(along) / whole).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + along * t)).length()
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

/// The node drawn topmost at the world point `world`, which is the pixel `pixel` of the picture,
/// or `None` when nothing is there.
pub fn pick(
    tree: &SceneTree,
    textures: &Textures,
    world: Vec2,
    pixel: Vec2,
) -> Option<Handle<Node>> {
    if !world.is_finite() || !pixel.is_finite() {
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
            let local = inverse.apply(if item.fixed { pixel } else { world });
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
        assert_eq!(
            pick(&t, &tex, Vec2::new(10.0, 10.0), Vec2::new(10.0, 10.0)),
            Some(back)
        );
        assert_eq!(
            pick(&t, &tex, Vec2::new(75.0, 75.0), Vec2::new(75.0, 75.0)),
            Some(front)
        );
        assert_eq!(
            pick(&t, &tex, Vec2::new(500.0, 5.0), Vec2::new(500.0, 5.0)),
            None
        );
        t.set_property(back, "z_index", Variant::Int(9)).unwrap();
        assert_eq!(
            pick(&t, &tex, Vec2::new(75.0, 75.0), Vec2::new(75.0, 75.0)),
            Some(back)
        );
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
        assert_eq!(
            pick(&t, &tex, Vec2::new(4.0, 4.0), Vec2::new(4.0, 4.0)),
            Some(p)
        );
        assert_eq!(
            pick(&t, &tex, Vec2::new(18.0, 18.0), Vec2::new(18.0, 18.0)),
            None
        );
        t.set_property(p, "visible", Variant::Bool(false)).unwrap();
        assert_eq!(
            pick(&t, &tex, Vec2::new(4.0, 4.0), Vec2::new(4.0, 4.0)),
            None
        );
    }

    #[test]
    fn hostile_points_and_degenerate_transforms_find_nothing() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let r = rect(&mut t, "R", (0.0, 0.0), 10.0);
        t.set_property(r, "scale", Variant::Vec2(Vec2::new(0.0, 0.0)))
            .unwrap();
        let tex = Textures::new();
        assert_eq!(
            pick(&t, &tex, Vec2::new(1.0, 1.0), Vec2::new(1.0, 1.0)),
            None
        );
        assert_eq!(
            pick(&t, &tex, Vec2::new(f32::NAN, 0.0), Vec2::new(f32::NAN, 0.0)),
            None
        );
        assert_eq!(
            pick(
                &t,
                &tex,
                Vec2::new(f32::INFINITY, 0.0),
                Vec2::new(f32::INFINITY, 0.0)
            ),
            None
        );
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
        assert_eq!(
            pick(&t, &tex, Vec2::new(119.0, 109.0), Vec2::new(119.0, 109.0)),
            Some(boxed)
        );
        assert_eq!(
            pick(&t, &tex, Vec2::new(121.0, 100.0), Vec2::new(121.0, 100.0)),
            None
        );
        assert_eq!(
            pick(&t, &tex, Vec2::new(300.0, 109.0), Vec2::new(300.0, 109.0)),
            Some(ball)
        );
        assert_eq!(
            pick(&t, &tex, Vec2::new(312.0, 100.0), Vec2::new(312.0, 100.0)),
            None
        );
        assert_eq!(
            pick(&t, &tex, Vec2::new(5.0, -5.0), Vec2::new(5.0, -5.0)),
            Some(cam)
        );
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
        assert_eq!(
            pick(&t, &tex, Vec2::new(100.0, 100.0), Vec2::new(100.0, 100.0)),
            Some(sprite)
        );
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
        assert_eq!(pick(&t, &Textures::new(), Vec2::ZERO, Vec2::ZERO), None);
    }

    #[test]
    fn world_and_image_points_are_inverse() {
        let cam = Camera::new(Vec2::new(3.0, -4.0), Vec2::new(2.0, 4.0));
        let p = Vec2::new(7.0, 9.0);
        let image = world_to_image(Some(cam), 200, 100, p);
        assert_eq!(image_to_world(Some(cam), 200, 100, image), p);
        assert_eq!(world_to_image(None, 200, 100, p), p);
    }

    #[test]
    fn limits_hold_the_view_and_a_narrow_room_sits_in_the_middle() {
        let mut cam = Camera::new(Vec2::new(0.0, 500.0), Vec2::new(2.0, 2.0));
        cam.low = Vec2::new(0.0, 0.0);
        cam.high = Vec2::new(1000.0, 40.0);
        // A 200 by 100 image at twice the size shows 100 by 50 of the world.
        assert_eq!(cam.eye(200, 100), Vec2::new(50.0, 20.0));
        assert_eq!(
            image_to_world(Some(cam), 200, 100, Vec2::ZERO),
            Vec2::new(0.0, -5.0)
        );
    }

    #[test]
    fn image_points_follow_the_camera() {
        assert_eq!(
            image_to_world(None, 100, 100, Vec2::new(5.0, 6.0)),
            Vec2::new(5.0, 6.0)
        );
        let cam = Camera::new(Vec2::new(10.0, 20.0), Vec2::new(2.0, 2.0));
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
        let flat = Camera::new(Vec2::ZERO, Vec2::new(0.0, 0.0));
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

    fn child(t: &mut SceneTree, of: Handle<Node>, kind: &str, at: (f32, f32)) -> Handle<Node> {
        let h = t.add_child(of, kind, kind).unwrap();
        let at = Variant::Vec2(Vec2::new(at.0, at.1));
        t.set_property(h, "position", at).unwrap();
        h
    }

    #[test]
    fn a_body_leaves_its_shapes_to_the_nodes_that_are_them() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let body = child(&mut t, root, "StaticBody2D", (100.0, 0.0));
        let shape = child(&mut t, body, "CollisionShape2D", (0.0, 50.0));
        t.set_property(shape, "size", Variant::Vec2(Vec2::new(20.0, 10.0)))
            .unwrap();
        let Some(Guide::Shape { lines, corners, .. }) = guide(&t, body) else {
            panic!("a body has a shape");
        };
        assert!(lines.is_empty());
        assert_eq!(corners[0], Vec2::new(90.0, 44.0));
        assert_eq!(corners[2], Vec2::new(110.0, 56.0));
        let Some(Guide::Shape { lines, active, .. }) = guide(&t, shape) else {
            panic!("a shape has a guide");
        };
        assert!(active && lines[0].1);
        assert_eq!(lines[0].0[0], Vec2::new(90.0, 45.0));
        t.set_property(shape, "disabled", Variant::Bool(true))
            .unwrap();
        assert!(matches!(
            guide(&t, shape),
            Some(Guide::Shape { active: false, .. })
        ));
    }

    #[test]
    fn rays_and_joints_show_how_far_they_reach() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let ray = child(&mut t, root, "RayCast2D", (10.0, 0.0));
        let to = Variant::Vec2(Vec2::new(40.0, 0.0));
        t.set_property(ray, "target_position", to).unwrap();
        let g = guide(&t, ray).unwrap();
        assert_eq!(g.lines()[0].0, [Vec2::new(10.0, 0.0), Vec2::new(50.0, 0.0)]);
        let spring = child(&mut t, root, "DampedSpringJoint2D", (0.0, 5.0));
        t.set_property(spring, "length", Variant::Float(30.0))
            .unwrap();
        let g = guide(&t, spring).unwrap();
        assert_eq!(g.lines()[0].0[1], Vec2::new(0.0, 35.0));
        let pin = child(&mut t, root, "PinJoint2D", (7.0, 8.0));
        let at = Vec2::new(7.0, 8.0);
        let lines = Vec::new();
        assert_eq!(guide(&t, pin), Some(Guide::Mark { at, lines }));
        assert_eq!(guide(&t, root), None);
    }

    #[test]
    fn a_running_game_is_shown_only_the_shapes_with_nothing_drawn_in_them() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let tex = Textures::new();
        let body = child(&mut t, root, "RigidBody2D", (0.0, 0.0));
        let shape = child(&mut t, body, "CollisionShape2D", (0.0, 0.0));
        child(&mut t, root, "RayCast2D", (0.0, 0.0));
        child(&mut t, root, "Camera2D", (0.0, 0.0));
        let seen = |t: &SceneTree| -> Vec<Handle<Node>> {
            bare_guides(t, &tex).into_iter().map(|(h, _)| h).collect()
        };
        assert_eq!(seen(&t), [body, shape]);
        let paint = child(&mut t, body, "ColorRect", (0.0, 0.0));
        t.set_property(paint, "size", Variant::Vec2(Vec2::new(9.0, 9.0)))
            .unwrap();
        assert!(seen(&t).is_empty());
    }
}
