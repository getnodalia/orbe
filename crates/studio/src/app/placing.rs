// SPDX-License-Identifier: MIT
//! Files let go on the view: a picture, a model, a sound or another scene goes in the scene where
//! it was dropped, on the ground or on what is under the pointer.

use super::*;
use orbe_math::Vec3;
use orbe_render3d::{pick, Ray, Scene3d};

/// Where in the scene something was let go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Spot {
    /// A place of a flat scene.
    Flat(Vec2),
    /// A place of a scene in space.
    Space(Vec3),
    /// A place on the floor, or on top of something: what goes there stands on it.
    Floor(Vec3),
}

/// Something let go on the floor whose size is not known yet.
#[derive(Clone, Copy)]
pub(super) struct Landing {
    node: Handle<Node>,
    at: Vec3,
    /// Whether the view has been drawn with it, so its files have been asked for.
    asked: bool,
}

/// How many times the camera's distance away the ground still counts as under the pointer:
/// further off, a small move of the hand is a long way.
const REACH: f32 = 6.0;

/// The place under `ray`: the surface it meets first, else the ground, else as far as what the
/// camera, `distance` away, looks at.
pub(crate) fn under(scene: Option<&Scene3d>, ray: &Ray, distance: f32) -> Spot {
    let along = |t: f32| ray.origin + ray.direction * t;
    if let Some((scene, hit)) = scene.and_then(|scene| Some((scene, pick(scene, ray)?))) {
        let at = along(hit.distance);
        // Something let fall just before the surface stays there only when it can be stood on.
        let step = (hit.distance * 0.002).max(1e-4);
        let fall = Ray {
            origin: at - ray.direction * step + Vec3::Y * step,
            direction: -Vec3::Y,
        };
        let stands = pick(scene, &fall).is_some_and(|floor| floor.distance < step * 4.0);
        return if stands {
            Spot::Floor(at)
        } else {
            Spot::Space(at)
        };
    }
    let ground = -ray.origin.y / ray.direction.y;
    if ground.is_finite() && ground > 0.0 && ground < distance * REACH {
        // The ground is at no height at all, whatever the rounding says.
        return Spot::Floor(Vec3 {
            y: 0.0,
            ..along(ground)
        });
    }
    Spot::Space(along(distance))
}

impl Studio {
    /// The file over the view that can go in the scene, marked, and whether it was let go now.
    pub(super) fn file_over_view(
        &self,
        ui: &Ui,
        look: &Look,
        view: &egui::Response,
        space: bool,
    ) -> Option<(PathBuf, bool)> {
        if self.play.is_some() {
            return None;
        }
        let file = view.dnd_hover_payload::<PathBuf>()?;
        let taken = match files::Kind::of(&file, file.is_dir()) {
            files::Kind::Scene | files::Kind::Model | files::Kind::Image | files::Kind::Sound => {
                true
            }
            files::Kind::Paint => space,
            _ => false,
        };
        if !taken {
            return None;
        }
        files::outline(ui, look, view.rect);
        let let_go = view.dnd_release_payload::<PathBuf>().is_some();
        Some(((*file).clone(), let_go))
    }

    /// Adds what `file` holds at `spot`, under the root of the scene.
    pub(super) fn place_file(&mut self, file: &Path, spot: Spot) {
        let root = self.editor.tree().root();
        let framed = self.space_framed;
        self.editor.select(Some(root));
        let space = !matches!(spot, Spot::Flat(_));
        match files::Kind::of(file, file.is_dir()) {
            files::Kind::Scene => self.add_scene(file),
            files::Kind::Model => self.add_model(file),
            files::Kind::Image if space => self.add_with(file, "Sprite3D", "texture"),
            files::Kind::Image => self.add_image(file),
            files::Kind::Sound if space => self.add_with(file, "AudioStreamPlayer3D", "stream"),
            files::Kind::Sound => self.add_with(file, "AudioStreamPlayer2D", "stream"),
            _ => return,
        }
        // It was put where the person is looking, so the camera stays.
        self.space_framed = framed;
        let Some(node) = self.editor.selection().filter(|node| *node != root) else {
            return;
        };
        let kind = self.editor.tree().node(node).map_or("", Node::kind);
        match (spot, orbe_classes::family(kind)) {
            (Spot::Flat(at), orbe_classes::Family::Flat) => {
                let holds = orbe_render::world_transform(self.editor.tree(), root).inverse();
                if let Some(holds) = holds {
                    self.put(node, Variant::Vec2(holds.apply(at)));
                }
            }
            (Spot::Space(at) | Spot::Floor(at), orbe_classes::Family::Space) => {
                self.put_in_space(node, at);
                if let Spot::Floor(_) = spot {
                    self.landing = Some(Landing {
                        node,
                        at,
                        asked: false,
                    });
                    self.ctx.request_repaint();
                }
            }
            _ => {}
        }
    }

    /// Stands what was let go on the floor on its lowest point, once its files have arrived and
    /// its size is known. It is part of adding it, not a step of its own.
    pub(super) fn land(&mut self) {
        let Some(mut landing) = self.landing.take() else {
            return;
        };
        // The files are asked for when the view is drawn.
        if !landing.asked || self.assets.loading() {
            landing.asked = true;
            self.landing = Some(landing);
            self.ctx.request_repaint();
            return;
        }
        let Landing { node, at, .. } = landing;
        // Taken back or moved in the meantime: it is where the person wants it.
        let there = self.in_its_parent(node, at);
        if there.is_none() || self.editor.tree().property(node, "position") != there.as_ref() {
            return;
        }
        if let Some(low) = self.lowest(node) {
            self.put_in_space(node, at + Vec3::Y * (at.y - low));
        }
    }

    /// The `position` that puts `node` at `at`, a place of the world.
    fn in_its_parent(&self, node: Handle<Node>, at: Vec3) -> Option<Variant> {
        let tree = self.editor.tree();
        tree.node(node)?;
        let holds = orbe_collision::space::parent_transform(tree, node).inverse()?;
        Some(Variant::Vec3(holds.transform_point(at)))
    }

    fn put_in_space(&mut self, node: Handle<Node>, at: Vec3) {
        if let Some(place) = self.in_its_parent(node, at) {
            self.put(node, place);
        }
    }

    fn put(&mut self, node: Handle<Node>, place: Variant) {
        if let Err(e) = self.editor.begin_with(node, "position", place) {
            self.status = Some((e.to_string(), true));
        }
    }

    /// How low what is seen of `node` and of what it holds reaches.
    fn lowest(&self, node: Handle<Node>) -> Option<f32> {
        let tree = self.editor.tree();
        let part = tree.subtree(node);
        let scene = orbe_render3d::build_scene3d_with(tree, self.assets.models());
        scene
            .objects
            .iter()
            .filter(|object| object.source.is_some_and(|source| part.contains(&source)))
            .flat_map(orbe_render3d::Object::box_corners)
            .map(|corner| corner.y)
            .filter(|y| y.is_finite())
            .reduce(f32::min)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_dropped_lands_on_the_ground_or_in_the_air_before_the_camera() {
        let down = Vec3::new(0.0, -1.0, 0.0);
        let ray = |direction| Ray {
            origin: Vec3::new(2.0, 5.0, 1.0),
            direction,
        };
        assert_eq!(
            under(None, &ray(down), 5.0),
            Spot::Floor(Vec3::new(2.0, 0.0, 1.0))
        );
        // Up at the sky, or level with the ground: as far as the camera looks.
        assert_eq!(
            under(None, &ray(Vec3::Y), 5.0),
            Spot::Space(Vec3::new(2.0, 10.0, 1.0))
        );
        assert_eq!(
            under(None, &ray(Vec3::X), 5.0),
            Spot::Space(Vec3::new(7.0, 5.0, 1.0))
        );
    }

    #[test]
    fn things_stand_on_what_is_level_and_not_on_a_wall() {
        let text = "orbe_scene 1\nnode \"World\" \"Node3D\"\nnode \"Box\" \"MeshInstance3D\" parent \".\"\nmesh = \"cube\"\nsize = vec3(2, 1, 2)\nposition = vec3(0, 0.5, 0)\n";
        let tree = orbe_scene::SceneTree::from_text(text).unwrap();
        let models = orbe_render3d::Models::default();
        let scene = orbe_render3d::build_scene3d_with(&tree, &models);
        let hits = |origin, direction| under(Some(&scene), &Ray { origin, direction }, 5.0);
        match hits(Vec3::new(0.2, 4.0, 0.3), -Vec3::Y) {
            Spot::Floor(at) => assert!((at.y - 1.0).abs() < 1e-3, "{at:?}"),
            other => panic!("{other:?}"),
        }
        match hits(Vec3::new(0.2, 0.4, 6.0), -Vec3::Z) {
            Spot::Space(at) => assert!((at.z - 1.0).abs() < 1e-3, "{at:?}"),
            other => panic!("{other:?}"),
        }
    }
}
