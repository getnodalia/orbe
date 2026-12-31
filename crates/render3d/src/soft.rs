// SPDX-License-Identifier: MIT
//! How a `SoftBody3D` is drawn: its mesh, cut fine enough to bend, with its corners where the
//! physics has taken them.
//!
//! The physics knows the points of a body as [`orbe_physics3d::weld`] finds them among the corners
//! of its triangles, and writes where they are to `soft_points`. The same is done here, so that
//! both agree on which point is which.

use crate::land::Land;
use crate::mesh::Mesh;
use crate::model::Models;
use crate::scene::{drawn, float, Object};
use orbe_core::{Handle, Variant};
use orbe_math::{Mat4, Vec3};
use orbe_physics3d::{weld, MAX_SOFT_POINTS};
use orbe_scene::{Node, SceneTree};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

pub(crate) const KIND: &str = "SoftBody3D";
/// Triangles a mesh is cut into, when it does not say how fine.
const ENOUGH: usize = 400;
/// Most times each triangle is cut in four.
const MAX_DETAIL: usize = 5;
/// Most meshes kept ready.
const MAX_KEPT: usize = 64;

/// The meshes of a body, ready to be moved.
pub(crate) struct Ready {
    /// What they come from, kept so that no other mesh takes its place in memory.
    from: Vec<Arc<Mesh>>,
    parts: Vec<Part>,
    points: usize,
    /// Whether its surface ends somewhere, so that both sides of it are seen.
    open: bool,
}

struct Part {
    mesh: Arc<Mesh>,
    /// The point of the body each vertex is at.
    point: Vec<u32>,
    /// The vertices that share a normal: those at one point that already looked much the same way.
    group: Vec<u32>,
    groups: usize,
}

impl Ready {
    /// The triangles of the body, as the physics takes them.
    pub(crate) fn triangles(&self) -> Vec<[Vec3; 3]> {
        self.parts.iter().flat_map(|p| triangles(&p.mesh)).collect()
    }
}

/// The triangles of a mesh.
pub(crate) fn triangles(mesh: &Mesh) -> impl Iterator<Item = [Vec3; 3]> + '_ {
    mesh.indices().as_chunks::<3>().0.iter().filter_map(|c| {
        let &[a, b, c] = c;
        let at = |i: u32| mesh.positions().get(i as usize).copied();
        Some([at(a)?, at(b)?, at(c)?])
    })
}

/// `mesh` with each triangle cut in four.
fn finer(mesh: &Mesh) -> Option<Mesh> {
    let (mut positions, mut normals) = (mesh.positions().to_vec(), mesh.normals().to_vec());
    let mut uvs = mesh.uvs().to_vec();
    let mut halves: HashMap<(u32, u32), u32> = HashMap::new();
    let mut indices = Vec::with_capacity(mesh.indices().len() * 4);
    let mut half = |a: u32, b: u32| -> Option<u32> {
        if let Some(i) = halves.get(&(a.min(b), a.max(b))) {
            return Some(*i);
        }
        let (i, j) = (a as usize, b as usize);
        let middle = (*positions.get(i)? + *positions.get(j)?) * 0.5;
        let way = *normals.get(i)? + *normals.get(j)?;
        let way = way.normalized().unwrap_or(Vec3::Y);
        if let (Some([u, v]), Some([x, y])) = (uvs.get(i), uvs.get(j)) {
            let uv = [(u + x) * 0.5, (v + y) * 0.5];
            uvs.push(uv);
        }
        let new = positions.len() as u32;
        positions.push(middle);
        normals.push(way);
        halves.insert((a.min(b), a.max(b)), new);
        Some(new)
    };
    for &[a, b, c] in mesh.indices().as_chunks::<3>().0 {
        let (ab, bc, ca) = (half(a, b)?, half(b, c)?, half(c, a)?);
        indices.extend([a, ab, ca, ab, b, bc, ca, bc, c, ab, bc, ca]);
    }
    Mesh::new(positions, normals, indices)
        .and_then(|m| m.with_uvs(uvs))
        .ok()
}

/// How many times to cut each triangle of a mesh of `count` in four.
fn cuts(count: usize, detail: Option<usize>) -> usize {
    // A closed mesh has about half as many points as triangles.
    let most = |n: usize| count.saturating_mul(1 << (2 * n)) <= MAX_SOFT_POINTS * 2;
    let wanted = detail.unwrap_or_else(|| {
        (0..MAX_DETAIL)
            .find(|n| count.saturating_mul(1 << (2 * n)) >= ENOUGH)
            .unwrap_or(MAX_DETAIL)
    });
    (0..=wanted.min(MAX_DETAIL))
        .rev()
        .find(|n| most(*n))
        .unwrap_or(0)
}

fn make(from: Vec<Arc<Mesh>>, detail: Option<usize>) -> Ready {
    let count = from.iter().map(|m| m.indices().len() / 3).sum();
    let cut = cuts(count, detail);
    let meshes: Vec<Arc<Mesh>> = from
        .iter()
        .map(|mesh| {
            let mut fine = Arc::clone(mesh);
            for _ in 0..cut {
                match finer(&fine) {
                    Some(next) => fine = Arc::new(next),
                    None => break,
                }
            }
            fine
        })
        .collect();
    let corners = meshes.iter().flat_map(|m| triangles(m)).flatten();
    let (points, which) = weld(corners);
    let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
    for &[a, b, c] in which.as_chunks::<3>().0 {
        for (a, b) in [(a, b), (b, c), (c, a)] {
            if a != b {
                *edges.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
    }
    let mut which = which.into_iter();
    let parts = meshes
        .into_iter()
        .map(|mesh| {
            let mut point = vec![u32::MAX; mesh.positions().len()];
            for (i, p) in mesh.indices().iter().zip(&mut which) {
                if let Some(of) = point.get_mut(*i as usize) {
                    *of = p;
                }
            }
            // The normals already found at each point, and which group each began.
            let mut found: HashMap<u32, Vec<(Vec3, u32)>> = HashMap::new();
            let mut groups = 0;
            let group = point
                .iter()
                .zip(mesh.normals())
                .map(|(p, n)| {
                    let here = found.entry(*p).or_default();
                    match here.iter().find(|(m, _)| m.dot(*n) > 0.9) {
                        Some((_, g)) => *g,
                        None => {
                            here.push((*n, groups));
                            groups += 1;
                            groups - 1
                        }
                    }
                })
                .collect();
            Part {
                mesh,
                point,
                group,
                groups: groups as usize,
            }
        })
        .collect();
    Ready {
        from,
        parts,
        points: points.len(),
        open: edges.values().any(|n| *n == 1),
    }
}

/// The meshes `from` cut as the node says, made once.
fn ready(tree: &SceneTree, h: Handle<Node>, from: Vec<Arc<Mesh>>) -> Arc<Ready> {
    type Kept = Vec<(Option<usize>, Arc<Ready>)>;
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    // 0 is as fine as it takes, 1 is as it comes, and each one more cuts it once.
    let detail = float(tree, h, "detail").filter(|d| *d >= 1.0);
    let detail = detail.map(|d| (d - 1.0).min(MAX_DETAIL as f32) as usize);
    let mut kept = KEPT
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let same = |r: &Ready| {
        r.from.len() == from.len() && r.from.iter().zip(&from).all(|(a, b)| Arc::ptr_eq(a, b))
    };
    let at = kept.iter().position(|(d, r)| *d == detail && same(r));
    let one = match at {
        Some(at) => kept.remove(at),
        None => (detail, Arc::new(make(from, detail))),
    };
    let made = Arc::clone(&one.1);
    // The last one used is the last to go.
    kept.push(one);
    if kept.len() > MAX_KEPT {
        kept.remove(0);
    }
    made
}

/// The triangles of a body at rest, in the node's own space.
pub(crate) fn body(tree: &SceneTree, h: Handle<Node>, meshes: Vec<Arc<Mesh>>) -> Vec<[Vec3; 3]> {
    ready(tree, h, meshes).triangles()
}

impl Part {
    /// The mesh with its vertices where `points` are.
    fn moved(&self, points: &[Vec3]) -> Option<Mesh> {
        let positions: Vec<Vec3> = self
            .point
            .iter()
            .map(|p| points.get(*p as usize).copied().unwrap_or(Vec3::ZERO))
            .collect();
        let mut ways = vec![Vec3::ZERO; self.groups];
        let corners = self.mesh.indices().as_chunks::<3>().0;
        for c in corners {
            let [a, b, c] = c.map(|i| i as usize);
            let (Some(&p), Some(&q), Some(&r)) =
                (positions.get(a), positions.get(b), positions.get(c))
            else {
                continue;
            };
            // As long as twice its area, so that large triangles count for more.
            let way = (q - p).cross(r - p);
            for i in [a, b, c] {
                let g = self.group.get(i).map(|g| *g as usize);
                if let Some(w) = g.and_then(|g| ways.get_mut(g)) {
                    *w = *w + way;
                }
            }
        }
        let normals = self
            .group
            .iter()
            .map(|g| {
                let way = ways.get(*g as usize).copied().unwrap_or(Vec3::Y);
                // The cross product of small triangles is very short.
                (way * 1e6).normalized().unwrap_or(Vec3::Y)
            })
            .collect();
        Mesh::new(positions, normals, self.mesh.indices().to_vec())
            .and_then(|m| m.with_uvs(self.mesh.uvs().to_vec()))
            .ok()
    }
}

/// Where the physics has the points of the node, when it has as many as `count`.
fn taken(tree: &SceneTree, h: Handle<Node>, count: usize) -> Option<Vec<Vec3>> {
    let Some(Variant::Array(all)) = tree.property(h, "soft_points") else {
        return None;
    };
    if all.len() != count {
        return None;
    }
    all.iter()
        .map(|p| match p {
            Variant::Vec3(p) if p.is_finite() => Some(*p),
            _ => None,
        })
        .collect()
}

/// What a soft body draws.
pub(crate) fn objects(
    tree: &SceneTree,
    h: Handle<Node>,
    world: Mat4,
    models: &Models,
) -> Vec<Object> {
    let mut all = drawn(tree, h, world, models, &Land::default());
    let ready = ready(tree, h, all.iter().map(|o| Arc::clone(&o.mesh)).collect());
    let points = taken(tree, h, ready.points);
    for (object, part) in all.iter_mut().zip(&ready.parts) {
        object.skin.double_sided |= ready.open;
        let moved = points.as_ref().and_then(|p| part.moved(p));
        match moved {
            Some(mesh) => {
                object.mesh = Arc::new(mesh);
                // The points are in the world already.
                object.world = Mat4::IDENTITY;
            }
            None => object.mesh = Arc::clone(&part.mesh),
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_scene3d, node_triangles};

    fn scene(mesh: &str) -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let h = t.add_child(t.root(), "Soft", KIND).unwrap();
        t.set_property(h, "mesh", Variant::Str(mesh.into()))
            .unwrap();
        (t, h)
    }

    fn points(t: &SceneTree, h: Handle<Node>) -> Vec<Vec3> {
        weld(
            node_triangles(t, h, &Models::default())
                .into_iter()
                .flatten(),
        )
        .0
    }

    #[test]
    fn a_plain_mesh_is_cut_fine_enough_to_bend() {
        let (mut t, h) = scene("plane");
        assert_eq!(node_triangles(&t, h, &Models::default()).len(), 512);
        assert_eq!(points(&t, h).len(), 17 * 17);
        t.set_property(h, "detail", Variant::Int(2)).unwrap();
        assert_eq!(points(&t, h).len(), 9);
        t.set_property(h, "detail", Variant::Int(900)).unwrap();
        assert_eq!(points(&t, h).len(), 33 * 33);
        // One that is fine already stays as it is, and no detail makes too many points.
        let (mut t, h) = scene("sphere");
        let before = points(&t, h).len();
        assert_eq!(
            before,
            32 * 15 + 2,
            "its seam and its poles are single points"
        );
        t.set_property(h, "detail", Variant::Int(6)).unwrap();
        assert!((before..=MAX_SOFT_POINTS).contains(&points(&t, h).len()));
        assert_eq!(cuts(usize::MAX, None), 0);
    }

    #[test]
    fn it_is_drawn_where_the_physics_has_it() {
        let (mut t, h) = scene("cube");
        let at = Variant::Vec3(Vec3::new(0.0, 4.0, 0.0));
        t.set_property(h, "position", at).unwrap();
        let rest = &build_scene3d(&t).objects[0];
        assert!(!rest.skin.double_sided, "a closed one shows its outside");
        assert_eq!(rest.world.transform_point(Vec3::ZERO).y, 4.0);
        // Twice as high and moved aside, in the world.
        let to = |p: &Vec3| Vec3::new(p.x + 1.0, p.y * 2.0, p.z);
        let moved: Vec<Vec3> = points(&t, h).iter().map(to).collect();
        let list = |p: &[Vec3]| Variant::Array(p.iter().map(|p| Variant::Vec3(*p)).collect());
        t.set_property(h, "soft_points", list(&moved)).unwrap();
        let scene = build_scene3d(&t);
        let object = &scene.objects[0];
        assert_eq!(object.world, Mat4::IDENTITY);
        let (low, high) = object.mesh.bounds();
        assert_eq!(
            (low, high),
            (Vec3::new(0.5, -1.0, -0.5), Vec3::new(1.5, 1.0, 0.5))
        );
        assert_eq!(object.mesh.uvs().len(), object.mesh.positions().len());
        // Its corners stay sharp.
        for n in object.mesh.normals() {
            let most = n.x.abs().max(n.y.abs()).max(n.z.abs());
            assert!(most > 0.999, "{n:?}");
        }
        // A list of another length is of another shape.
        t.set_property(h, "soft_points", list(&moved[1..])).unwrap();
        assert_ne!(build_scene3d(&t).objects[0].world, Mat4::IDENTITY);
    }

    #[test]
    fn a_ball_stays_smooth_across_its_seam_and_a_cloth_shows_both_sides() {
        let (mut t, h) = scene("sphere");
        let all = points(&t, h).iter().map(|p| Variant::Vec3(*p)).collect();
        t.set_property(h, "soft_points", Variant::Array(all))
            .unwrap();
        let scene3d = build_scene3d(&t);
        let mesh = &scene3d.objects[0].mesh;
        for (p, n) in mesh.positions().iter().zip(mesh.normals()) {
            assert!(p.normalized().unwrap().dot(*n) > 0.99, "{p:?} {n:?}");
        }
        let (t, _) = scene("plane");
        assert!(build_scene3d(&t).objects[0].skin.double_sided);
    }

    #[test]
    fn the_same_mesh_is_made_ready_once() {
        let (t, h) = scene("plane");
        let mesh = || vec![crate::scene::mesh_of(&t, h).unwrap()];
        assert!(Arc::ptr_eq(&ready(&t, h, mesh()), &ready(&t, h, mesh())));
        let (t, h) = scene("nothing");
        assert!(build_scene3d(&t).objects.is_empty());
        assert!(node_triangles(&t, h, &Models::default()).is_empty());
    }
}
