// SPDX-License-Identifier: MIT
//! What the particles of 3D emitters and the feet of models land on: the still bodies of a scene and, while it is edited
//! and they have no bodies yet, the grids and the cut solids that will.

use std::cell::{Cell, OnceCell};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use orbe_collision::space::{fingerprint, pieces, world_transform, Pose};
use orbe_core::{Handle, Variant};
use orbe_math::{Mat4, Quat, Vec3};
use orbe_physics3d::{Form, Mesh, Piece, Shape, Still};
use orbe_scene::{Node, SceneTree};
use orbe_tiles::grid;

use crate::scene::node_triangles;
use crate::{csg_scene, terrain, Models};

/// Most forms kept ready.
const MAX_KEPT: usize = 4096;

type Kept = Vec<(u64, Arc<Form>)>;

/// The form that goes with `key`, made with `make` unless it was made before.
fn form(key: u64, make: impl FnOnce() -> Vec<Piece>) -> Arc<Form> {
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    let mut kept = KEPT
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    match kept.binary_search_by_key(&key, |(k, _)| *k) {
        Ok(at) => kept.get(at).map(|(_, f)| Arc::clone(f)),
        Err(at) => {
            let made = Arc::new(Form::new(&make()));
            if kept.len() >= MAX_KEPT {
                kept.clear();
            }
            let at = at.min(kept.len());
            kept.insert(at, (key, Arc::clone(&made)));
            Some(made)
        }
    }
    .unwrap_or_default()
}

/// Whether an emitter of the scene lets its particles land.
fn lands(tree: &SceneTree) -> bool {
    tree.subtree(tree.root()).into_iter().any(|h| {
        tree.node(h)
            .is_some_and(|n| orbe_particles::is_3d(n.kind()))
            && matches!(
                tree.property(h, "collision_mode"),
                Some(Variant::Int(1 | 2))
            )
    })
}

/// Whether the triangles of `h` get a body when the game starts, and have none yet.
fn will_have_a_body(tree: &SceneTree, h: Handle<Node>, node: &Node) -> bool {
    let asked = tree.property(h, "use_collision");
    let kind = |h| tree.node(h).map_or("", Node::kind);
    let wanted = if matches!(node.kind(), grid::KIND | terrain::KIND) {
        asked != Some(&Variant::Bool(false))
    } else {
        csg_scene::is_csg(node.kind())
            && asked == Some(&Variant::Bool(true))
            && !node.parent().is_some_and(|p| csg_scene::is_csg(kind(p)))
    };
    let made = |c: &Handle<Node>| kind(*c) == "StaticBody3D";
    wanted && !node.children().iter().any(made)
}

/// All of it, when some emitter needs it.
pub(crate) fn of(tree: &SceneTree, models: &Models) -> Still {
    if lands(tree) {
        all(tree, models, false)
    } else {
        Still::default()
    }
}

/// How deep models that take their hands to one another are followed.
const DEEPEST: u8 = 3;

/// The ground of one picture, read when the first foot asks for it.
#[derive(Default)]
pub(crate) struct Land {
    still: OnceCell<Still>,
    deep: Cell<u8>,
}

/// Gives back a step of [`Land::enter`].
pub(crate) struct Within<'a>(&'a Cell<u8>);

impl Drop for Within<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get().saturating_sub(1));
    }
}

impl Land {
    pub(crate) fn still(&self, tree: &SceneTree, models: &Models) -> &Still {
        self.still.get_or_init(|| all(tree, models, true))
    }

    /// One model deeper, until the answer is dropped; nothing when that is too deep.
    pub(crate) fn enter(&self) -> Option<Within<'_>> {
        let deep = self.deep.get();
        (deep < DEEPEST).then(|| {
            self.deep.set(deep + 1);
            Within(&self.deep)
        })
    }
}

/// What a body of these triangles is made of.
fn solid(triangles: &[[Vec3; 3]]) -> Vec<Piece> {
    let mesh = Mesh::new(triangles, false).map(Arc::new);
    let piece = mesh.and_then(|m| Piece::new(Shape::Mesh(m)));
    piece.into_iter().collect()
}

/// All the still bodies, and with `lifts` those that only go where they are taken.
fn all(tree: &SceneTree, models: &Models, lifts: bool) -> Still {
    let mut all = Vec::new();
    for h in tree.subtree(tree.root()) {
        let Some(node) = tree.node(h) else { continue };
        let mut hasher = DefaultHasher::new();
        if node.kind() == "StaticBody3D" || (lifts && node.kind() == "AnimatableBody3D") {
            let Some(pose) = Pose::of(tree, h) else {
                continue;
            };
            (h, fingerprint(tree, h)).hash(&mut hasher);
            let form = form(hasher.finish(), || pieces(tree, h));
            all.push((form, pose.position, pose.rotation));
        } else if will_have_a_body(tree, h, node) && node.kind() == terrain::KIND {
            // It may be large, so it is told by what it is made from.
            let world: Mat4 = world_transform(tree, h);
            orbe_land::print_of(tree, h).hash(&mut hasher);
            let of = world.cols.iter().flatten();
            of.for_each(|v| v.to_bits().hash(&mut hasher));
            let form = form(hasher.finish(), || {
                let mut triangles = node_triangles(tree, h, models);
                let all = triangles.iter_mut().flatten();
                all.for_each(|p| *p = world.transform_point(*p));
                solid(&triangles)
            });
            all.push((form, Vec3::ZERO, Quat::IDENTITY));
        } else if will_have_a_body(tree, h, node) {
            let world: Mat4 = world_transform(tree, h);
            let mut triangles = node_triangles(tree, h, models);
            for p in triangles.iter_mut().flatten() {
                *p = world.transform_point(*p);
                [p.x, p.y, p.z].map(f32::to_bits).hash(&mut hasher);
            }
            let form = form(hasher.finish(), || solid(&triangles));
            all.push((form, Vec3::ZERO, Quat::IDENTITY));
        }
    }
    Still::new(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(kind: &str, set: &[(&str, Variant)]) -> (SceneTree, Handle<Node>, Handle<Node>) {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let root = t.root();
        let e = t.add_child(root, "Rain", "CPUParticles3D").unwrap();
        t.set_property(e, "collision_mode", Variant::Int(1))
            .unwrap();
        let h = t.add_child(root, "Thing", kind).unwrap();
        let at = Variant::Vec3(Vec3::new(0.0, 3.0, 0.0));
        t.set_property(h, "position", at).unwrap();
        for (key, value) in set {
            t.set_property(h, key, value.clone()).unwrap();
        }
        (t, e, h)
    }

    /// How high a tiny ball that falls in the middle gets to.
    fn top(t: &SceneTree) -> Option<f32> {
        let still = of(t, &Models::default());
        let met = still.bump(Vec3::Y * 50.0, Vec3::Y * -50.0, 0.0);
        met.map(|m| m.at.y)
    }

    #[test]
    fn particles_land_on_still_bodies_wherever_they_are_moved() {
        let size = Variant::Vec3(Vec3::new(4.0, 2.0, 4.0));
        let (mut t, e, h) = scene("StaticBody3D", &[("size", size)]);
        assert!((top(&t).unwrap() - 4.0).abs() < 0.01);
        let lower = Variant::Vec3(Vec3::new(0.0, -3.0, 0.0));
        t.set_property(h, "position", lower).unwrap();
        assert!((top(&t).unwrap() + 2.0).abs() < 0.01);
        let taller = Variant::Vec3(Vec3::new(4.0, 6.0, 4.0));
        t.set_property(h, "size", taller).unwrap();
        assert!(top(&t).unwrap().abs() < 0.01);
        // Nothing is made ready when no emitter needs it.
        t.set_property(e, "collision_mode", Variant::Int(0))
            .unwrap();
        assert!(of(&t, &Models::default()).is_empty());
    }

    #[test]
    fn a_cut_solid_that_asks_for_a_body_stops_them_before_the_game_starts() {
        let (mut t, _, h) = scene("CSGBox3D", &[]);
        assert_eq!(top(&t), None);
        t.set_property(h, "use_collision", Variant::Bool(true))
            .unwrap();
        assert!((top(&t).unwrap() - 3.5).abs() < 0.01, "{:?}", top(&t));
        let (t, ..) = scene("RigidBody3D", &[]);
        assert_eq!(top(&t), None);
    }
}
