// SPDX-License-Identifier: MIT
//! What a `SubViewport` shows in the `SubViewportContainer` that holds it: its own part of the
//! scene, seen by its own `Camera2D`, such as a map in a corner or a second view.

use crate::draw::{camera, vec2};
use orbe_core::Handle;
use orbe_core::Variant;
use orbe_math::{Color, Transform2D, Vec2};
use orbe_scene::{Node, SceneTree};
use orbe_ui::local_transform;
use orbe_ui::Layout;

/// What shows behind a viewport that is not transparent: a mid grey, given in linear light.
pub(crate) const BACKGROUND: Color = Color {
    r: 0.074,
    g: 0.074,
    b: 0.074,
    a: 1.0,
};

/// How a viewport is drawn inside its container.
pub(crate) struct Shown {
    /// The size of its picture, before `scale`.
    pub size: Vec2,
    /// From the picture to the container: `stretch_shrink` enlarges it.
    pub scale: Transform2D,
    /// From the viewport's world to its picture.
    pub camera: Transform2D,
    pub transparent: bool,
}

/// The first `Camera2D` that is on under `viewport`, with where it is in the viewport's world.
fn eye(tree: &SceneTree, layout: &Layout, viewport: Handle<Node>) -> Option<(Handle<Node>, Vec2)> {
    let mut stack = vec![(viewport, Transform2D::IDENTITY)];
    while let Some((h, world)) = stack.pop() {
        let node = tree.node(h)?;
        if node.kind() == "Camera2D"
            && !matches!(tree.property(h, "enabled"), Some(Variant::Bool(false)))
        {
            return Some((h, world.origin));
        }
        for &child in node.children().iter().rev() {
            // A viewport inside has cameras of its own.
            if tree.node(child).is_some_and(|c| c.kind() != "SubViewport") {
                let local = local_transform(tree, Some(layout), child);
                stack.push((child, world.then(local)));
            }
        }
    }
    None
}

/// How `viewport` is shown, or `None` when no container holds it.
pub(crate) fn shown(tree: &SceneTree, layout: &Layout, viewport: Handle<Node>) -> Option<Shown> {
    let container = tree.node(viewport)?.parent()?;
    if tree.node(container)?.kind() != "SubViewportContainer" {
        return None;
    }
    let stretch = matches!(
        tree.property(container, "stretch"),
        Some(Variant::Bool(true))
    );
    let shrink = match tree.property(container, "stretch_shrink") {
        Some(Variant::Int(i)) if stretch => (*i).clamp(1, 32) as f32,
        _ => 1.0,
    };
    let size = if stretch {
        let room = layout.get(container)?.size;
        Vec2::new(room.x / shrink, room.y / shrink)
    } else {
        vec2(tree, viewport, "size").unwrap_or(Vec2::new(512.0, 512.0))
    };
    if !(size.x >= 1.0 && size.y >= 1.0) {
        return None;
    }
    let view = eye(tree, layout, viewport).map_or(Transform2D::IDENTITY, |(node, at)| {
        let zoom = vec2(tree, node, "zoom")
            .filter(|z| z.x > 0.0 && z.y > 0.0)
            .unwrap_or(Vec2::ONE);
        let centre = camera(tree, node, at, zoom).eye(size.x as u32, size.y as u32);
        let origin = Vec2::new(
            size.x / 2.0 - centre.x * zoom.x,
            size.y / 2.0 - centre.y * zoom.y,
        );
        Transform2D::from_rotation_scale_origin(0.0, zoom, origin)
    });
    Some(Shown {
        size,
        scale: Transform2D::from_rotation_scale_origin(0.0, Vec2::new(shrink, shrink), Vec2::ZERO),
        camera: view,
        transparent: matches!(
            tree.property(viewport, "transparent_bg"),
            Some(Variant::Bool(true))
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_draw_list, render, Image};

    fn scene(stretch: bool) -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let holder = t.add_child(root, "Map", "SubViewportContainer").unwrap();
        let set = |t: &mut SceneTree, h, k, v| t.set_property(h, k, v).unwrap();
        set(
            &mut t,
            holder,
            "position",
            Variant::Vec2(Vec2::new(4.0, 4.0)),
        );
        set(&mut t, holder, "size", Variant::Vec2(Vec2::new(8.0, 8.0)));
        set(&mut t, holder, "stretch", Variant::Bool(stretch));
        let inside = t.add_child(holder, "View", "SubViewport").unwrap();
        set(&mut t, inside, "size", Variant::Vec2(Vec2::new(8.0, 8.0)));
        let camera = t.add_child(inside, "Camera", "Camera2D").unwrap();
        set(
            &mut t,
            camera,
            "position",
            Variant::Vec2(Vec2::new(100.0, 100.0)),
        );
        let dot = t.add_child(inside, "Dot", "ColorRect").unwrap();
        set(
            &mut t,
            dot,
            "position",
            Variant::Vec2(Vec2::new(100.0, 100.0)),
        );
        set(&mut t, dot, "size", Variant::Vec2(Vec2::new(50.0, 50.0)));
        set(
            &mut t,
            dot,
            "color",
            Variant::Color(Color::new(1.0, 0.0, 0.0, 1.0)),
        );
        (t, inside)
    }

    fn picture(t: &SceneTree) -> Image {
        let list = build_draw_list(t);
        assert!(list.camera.is_none(), "the camera of a viewport is its own");
        render(&list, 16, 16, Color::new(0.0, 0.0, 0.0, 1.0)).unwrap()
    }

    #[test]
    fn a_viewport_shows_its_world_through_its_camera_and_no_further() {
        for stretch in [false, true] {
            let (t, _) = scene(stretch);
            let image = picture(&t);
            let at = |x, y| image.pixel(x, y).unwrap();
            assert_eq!(at(2, 2), [0, 0, 0, 255], "outside the container");
            assert_eq!(at(5, 5), [77, 77, 77, 255], "the viewport's background");
            assert_eq!(at(10, 10), [255, 0, 0, 255], "the dot at the camera");
            assert_eq!(at(13, 13), [0, 0, 0, 255], "cut at the viewport's edge");
        }
    }

    #[test]
    fn a_viewport_with_no_container_is_not_drawn() {
        let (mut t, view) = scene(false);
        let root = t.root();
        t.reparent(view, root).unwrap();
        assert!(build_draw_list(&t).items.is_empty());
    }
}
