// SPDX-License-Identifier: MIT
//! The `CSG*3D` nodes: the topmost one draws the solid made of its own shape and of the shapes
//! among its children, each joined, crossed or taken away by its `operation`, in their order.

use crate::csg::{combine, cross, dot, sub, Corner, Face, Operation, V3};
use crate::mesh::Mesh;
use crate::model::{is_model_path, Models};
use orbe_collision::space::{local_transform, vector};
use orbe_core::{Handle, Variant};
use orbe_math::{Mat4, Vec2, Vec3};
use orbe_scene::{Node, SceneTree};
use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Most shapes one solid is made of, how deep they may be nested and most faces of one shape.
const MOST_SHAPES: usize = 256;
const MOST_DEPTH: usize = 32;
const MOST_SHAPE_FACES: usize = 8_000;
/// Solids remembered between frames.
const REMEMBERED: usize = 64;

/// Whether `kind` is one of the CSG nodes.
pub(crate) fn is_csg(kind: &str) -> bool {
    matches!(
        kind,
        "CSGBox3D"
            | "CSGSphere3D"
            | "CSGCylinder3D"
            | "CSGTorus3D"
            | "CSGPolygon3D"
            | "CSGMesh3D"
            | "CSGCombiner3D"
    )
}

/// The faces of one surface of a solid and the node whose look they wear.
pub(crate) struct Part {
    pub mesh: Arc<Mesh>,
    pub wears: Handle<Node>,
}

fn float(tree: &SceneTree, h: Handle<Node>, key: &str, default: f32) -> f32 {
    crate::scene::float(tree, h, key).unwrap_or(default)
}

fn whole(tree: &SceneTree, h: Handle<Node>, key: &str, default: i64, low: i64, high: i64) -> u32 {
    let given = match tree.property(h, key) {
        Some(Variant::Int(i)) => *i,
        Some(Variant::Float(f)) if f.is_finite() => *f as i64,
        _ => default,
    };
    given.clamp(low, high) as u32
}

fn flag(tree: &SceneTree, h: Handle<Node>, key: &str, default: bool) -> bool {
    match tree.property(h, key) {
        Some(Variant::Bool(b)) => *b,
        _ => default,
    }
}

/// Triangles with the normals of their corners, in the shape's own space.
type Triangles = Vec<[(Vec3, Vec3); 3]>;

fn of_mesh(mesh: &Mesh, smooth: bool) -> Triangles {
    mesh.indices()
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|c| {
            let &[a, b, c] = c;
            let at = |i: u32| {
                let p = *mesh.positions().get(i as usize)?;
                Some((p, *mesh.normals().get(i as usize)?))
            };
            let mut t = [at(a)?, at(b)?, at(c)?];
            if !smooth {
                flatten(&mut t);
            }
            Some(t)
        })
        .collect()
}

fn flatten(t: &mut [(Vec3, Vec3); 3]) {
    let [a, b, c] = *t;
    if let Some(n) = (b.0 - a.0).cross(c.0 - a.0).normalized() {
        t.iter_mut().for_each(|corner| corner.1 = n);
    }
}

/// A ring-shaped solid around the Y axis.
fn torus(inner: f32, outer: f32, sides: u32, ring: u32, smooth: bool) -> Triangles {
    let (low, high) = (inner.min(outer).abs(), inner.max(outer).abs());
    let (middle, tube) = ((low + high) / 2.0, (high - low) / 2.0);
    let turn = |i: u32, n: u32| std::f32::consts::TAU * (i % n) as f32 / n as f32;
    let at = |i: u32, j: u32| {
        let (a, b) = (turn(i, sides), turn(j, ring));
        let around = Vec3::new(a.cos(), 0.0, a.sin());
        let normal = around * b.cos() + Vec3::Y * b.sin();
        (around * middle + normal * tube, normal)
    };
    let mut out = Vec::new();
    for i in 0..sides {
        for j in 0..ring {
            let (a, b, c, d) = (at(i, j), at(i, j + 1), at(i + 1, j + 1), at(i + 1, j));
            for mut t in [[a, b, c], [a, c, d]] {
                if !smooth {
                    flatten(&mut t);
                }
                out.push(t);
            }
        }
    }
    out
}

/// The triangles of a simple polygon, by cutting off one ear at a time.
fn ears(points: &[Vec2]) -> Vec<[Vec2; 3]> {
    let area = |a: Vec2, b: Vec2, c: Vec2| (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
    let twice: f32 = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| a.x * b.y - b.x * a.y)
        .sum();
    let mut left = points.to_vec();
    if twice < 0.0 {
        left.reverse();
    }
    let mut out = Vec::new();
    while left.len() >= 3 {
        let n = left.len();
        let around = |i: usize| {
            let a = left.get((i + n - 1) % n)?;
            Some((*a, *left.get(i)?, *left.get((i + 1) % n)?))
        };
        let ear = (0..n).find(|&i| {
            around(i).is_some_and(|(a, b, c)| {
                area(a, b, c) > 0.0
                    && !left.iter().any(|&p| {
                        p != a
                            && p != b
                            && p != c
                            && area(a, b, p) >= 0.0
                            && area(b, c, p) >= 0.0
                            && area(c, a, p) >= 0.0
                    })
            })
        });
        let Some((i, (a, b, c))) = ear.and_then(|i| Some((i, around(i)?))) else {
            break;
        };
        out.push([a, b, c]);
        left.remove(i);
    }
    out
}

/// A polygon pushed `depth` back along -Z.
fn extrusion(points: &[Vec2], depth: f32) -> Triangles {
    let mut out = Vec::new();
    let caps = ears(points);
    if caps.is_empty() || depth <= 0.0 {
        return out;
    }
    let at = |p: Vec2, z: f32| Vec3::new(p.x, p.y, z);
    for [a, b, c] in &caps {
        out.push([*a, *b, *c].map(|p| (at(p, 0.0), Vec3::Z)));
        out.push([*a, *c, *b].map(|p| (at(p, -depth), -Vec3::Z)));
    }
    let twice: f32 = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| a.x * b.y - b.x * a.y)
        .sum();
    for (&a, &b) in points.iter().zip(points.iter().cycle().skip(1)) {
        let (a, b) = if twice < 0.0 { (b, a) } else { (a, b) };
        for mut t in [
            [at(a, 0.0), at(a, -depth), at(b, -depth)],
            [at(a, 0.0), at(b, -depth), at(b, 0.0)],
        ]
        .map(|t| t.map(|p| (p, Vec3::Z)))
        {
            flatten(&mut t);
            out.push(t);
        }
    }
    out
}

/// The shape of one node by itself.
fn shape(tree: &SceneTree, h: Handle<Node>, kind: &str, models: &Models) -> Triangles {
    let smooth = flag(tree, h, "smooth_faces", true);
    let radius = float(tree, h, "radius", 0.5);
    let height = float(tree, h, "height", 2.0);
    let built = match kind {
        "CSGBox3D" => Mesh::cuboid(vector(tree, h, "size").unwrap_or(Vec3::ONE)).ok(),
        "CSGSphere3D" => Mesh::sphere(
            radius,
            whole(tree, h, "radial_segments", 12, 3, 64),
            whole(tree, h, "rings", 6, 2, 48),
        )
        .ok(),
        "CSGCylinder3D" => {
            let top = if flag(tree, h, "cone", false) {
                0.0
            } else {
                radius
            };
            let sides = whole(tree, h, "sides", 8, 3, 64);
            let mesh = Mesh::cylinder(top, radius, height, sides).ok();
            return mesh.map(|m| of_mesh(&m, smooth)).unwrap_or_default();
        }
        "CSGTorus3D" => {
            return torus(
                float(tree, h, "inner_radius", 0.5),
                float(tree, h, "outer_radius", 1.0),
                whole(tree, h, "sides", 8, 3, 64),
                whole(tree, h, "ring_sides", 6, 3, 48),
                smooth,
            );
        }
        "CSGPolygon3D" => {
            let points: Vec<Vec2> = match tree.property(h, "polygon") {
                Some(Variant::Array(all)) => all
                    .iter()
                    .take(256)
                    .filter_map(|v| match v {
                        Variant::Vec2(p) if p.is_finite() => Some(*p),
                        _ => None,
                    })
                    .collect(),
                _ => [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0)]
                    .map(|(x, y)| Vec2::new(x, y))
                    .to_vec(),
            };
            return extrusion(&points, float(tree, h, "depth", 1.0));
        }
        "CSGMesh3D" => {
            return match tree.property(h, "mesh") {
                Some(Variant::Str(path)) if is_model_path(path) => models
                    .get(path)
                    .map_or(&[][..], |m| &m.parts)
                    .iter()
                    .flat_map(|part| of_mesh(&part.mesh, true))
                    .take(MOST_SHAPE_FACES + 1)
                    .collect(),
                _ => crate::scene::mesh_of(tree, h)
                    .map(|m| of_mesh(&m, true))
                    .unwrap_or_default(),
            };
        }
        _ => None,
    };
    // Boxes are flat by their own normals; spheres follow `smooth_faces`.
    built
        .map(|m| of_mesh(&m, smooth || kind == "CSGBox3D"))
        .unwrap_or_default()
}

/// One shape of a solid, placed in the space of the topmost node.
struct Shape {
    faces: Vec<Face>,
    operation: Operation,
    /// How many of the shapes that follow are its children.
    children: usize,
}

fn wide(v: Vec3) -> V3 {
    [f64::from(v.x), f64::from(v.y), f64::from(v.z)]
}

/// Puts `triangles` where `place` says, turning them over when it mirrors.
fn placed(triangles: Triangles, place: &Mat4, surface: u16) -> Vec<Face> {
    let o = wide(place.transform_point(Vec3::ZERO));
    let axis = |v: Vec3| sub(wide(place.transform_point(v)), o);
    let (x, y, z) = (axis(Vec3::X), axis(Vec3::Y), axis(Vec3::Z));
    let mirrored = dot(x, cross(y, z)) < 0.0;
    let turned = [cross(y, z), cross(z, x), cross(x, y)];
    let normal = |n: Vec3| {
        let n = wide(n);
        let mut out = [0.0; 3];
        for (side, by) in turned.iter().zip(n) {
            out = [
                out[0] + side[0] * by,
                out[1] + side[1] * by,
                out[2] + side[2] * by,
            ];
        }
        let length = dot(out, out).sqrt();
        let sign = if mirrored { -1.0 } else { 1.0 };
        if length > 0.0 {
            out.map(|c| sign * c / length)
        } else {
            out
        }
    };
    triangles
        .into_iter()
        .filter_map(|t| {
            let mut corners = t.map(|(p, n)| Corner {
                at: wide(place.transform_point(p)),
                normal: normal(n),
            });
            if mirrored {
                corners.reverse();
            }
            corners
                .iter()
                .all(|c| c.at.iter().all(|v| v.is_finite()))
                .then_some(())?;
            Face::new(corners.to_vec(), surface)
        })
        .collect()
}

/// The shapes of the solid topped by `root`, in the order of the tree, and the nodes whose looks
/// their faces name.
fn gather(
    tree: &SceneTree,
    root: Handle<Node>,
    models: &Models,
) -> (Vec<Shape>, Vec<Handle<Node>>) {
    let mut shapes: Vec<Shape> = Vec::new();
    let mut looks = Vec::new();
    let mut todo = vec![(root, Mat4::IDENTITY, 0usize, None::<usize>)];
    while let Some((h, place, depth, parent)) = todo.pop() {
        let Some(node) = tree.node(h) else { continue };
        let index = shapes.len();
        if index >= MOST_SHAPES {
            break;
        }
        let surface = looks.len() as u16;
        looks.push(h);
        let mut triangles = shape(tree, h, node.kind(), models);
        if triangles.len() > MOST_SHAPE_FACES {
            triangles.clear();
        }
        let mut faces = placed(triangles, &place, surface);
        if flag(tree, h, "flip_faces", false) {
            faces.iter_mut().for_each(Face::turn_over);
        }
        let operation = match whole(tree, h, "operation", 0, 0, 2) {
            1 => Operation::Intersection,
            2 => Operation::Subtraction,
            _ => Operation::Union,
        };
        shapes.push(Shape {
            faces,
            operation,
            children: 0,
        });
        if let Some(parent) = parent.and_then(|p| shapes.get_mut(p)) {
            parent.children += 1;
        }
        if depth >= MOST_DEPTH {
            continue;
        }
        for &child in node.children().iter().rev() {
            let shown = !matches!(tree.property(child, "visible"), Some(Variant::Bool(false)));
            if shown && tree.node(child).is_some_and(|n| is_csg(n.kind())) {
                let place = place * local_transform(tree, child);
                todo.push((child, place, depth + 1, Some(index)));
            }
        }
    }
    (shapes, looks)
}

/// Joins the shapes, children into their parent from the deepest up. A shape too intricate to
/// cut is left out.
fn solve(mut shapes: Vec<Shape>) -> Vec<Face> {
    // Each entry is a finished solid and how it joins its parent, last child on top.
    let mut done: Vec<(Vec<Face>, Operation)> = Vec::new();
    while let Some(shape) = shapes.pop() {
        let mut solid = shape.faces;
        for _ in 0..shape.children {
            let Some((child, operation)) = done.pop() else {
                break;
            };
            if let Some(joined) = combine(solid.clone(), child, operation) {
                solid = joined;
            }
        }
        done.push((solid, shape.operation));
    }
    done.pop().map(|(faces, _)| faces).unwrap_or_default()
}

fn meshes(faces: Vec<Face>, looks: &[Handle<Node>]) -> Vec<(usize, Arc<Mesh>)> {
    let narrow = |v: V3| Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32);
    let mut out = Vec::new();
    for surface in 0..looks.len() {
        let (mut positions, mut normals, mut indices) = (Vec::new(), Vec::new(), Vec::new());
        for face in faces.iter().filter(|f| usize::from(f.surface) == surface) {
            let first = positions.len() as u32;
            for c in &face.corners {
                positions.push(narrow(c.at));
                normals.push(narrow(c.normal));
            }
            for i in 2..face.corners.len() as u32 {
                indices.extend([first, first + i - 1, first + i]);
            }
        }
        if let Ok(mesh) = Mesh::new(positions, normals, indices) {
            out.push((surface, Arc::new(mesh)));
        }
    }
    out
}

type Solid = Arc<Vec<(usize, Arc<Mesh>)>>;

thread_local! {
    static SOLIDS: RefCell<Vec<(u64, Solid)>> = const { RefCell::new(Vec::new()) };
}

/// What a solid is made of, to tell whether it has to be worked out again.
fn key(shapes: &[Shape]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for s in shapes {
        (s.operation, s.children, s.faces.len()).hash(&mut hasher);
        for f in &s.faces {
            f.surface.hash(&mut hasher);
            for c in &f.corners {
                c.at.map(f64::to_bits).hash(&mut hasher);
                c.normal.map(f64::to_bits).hash(&mut hasher);
            }
        }
    }
    hasher.finish()
}

/// The surfaces of the solid topped by `root`, in its own space.
pub(crate) fn parts(tree: &SceneTree, root: Handle<Node>, models: &Models) -> Vec<Part> {
    let (shapes, looks) = gather(tree, root, models);
    let key = key(&shapes);
    let known = SOLIDS.with(|all| {
        let all = all.borrow();
        all.iter().find(|(k, _)| *k == key).map(|(_, s)| s.clone())
    });
    let solid = known.unwrap_or_else(|| {
        let solid: Solid = Arc::new(meshes(solve(shapes), &looks));
        SOLIDS.with(|all| {
            let mut all = all.borrow_mut();
            if all.len() >= REMEMBERED {
                all.remove(0);
            }
            all.push((key, solid.clone()));
        });
        solid
    });
    solid
        .iter()
        .filter_map(|(surface, mesh)| {
            Some(Part {
                mesh: Arc::clone(mesh),
                wears: *looks.get(*surface)?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::build_scene3d;
    use orbe_math::Color;

    #[test]
    fn a_box_with_a_ball_taken_out_of_it_keeps_both_looks() {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let root = t.root();
        let body = t.add_child(root, "Body", "CSGBox3D").unwrap();
        t.set_property(body, "size", Variant::Vec3(Vec3::new(2.0, 2.0, 2.0)))
            .unwrap();
        let ball = t.add_child(body, "Ball", "CSGSphere3D").unwrap();
        t.set_property(ball, "operation", Variant::Int(2)).unwrap();
        t.set_property(ball, "radius", Variant::Float(1.3)).unwrap();
        let red = Variant::Color(Color::new(1.0, 0.0, 0.0, 1.0));
        t.set_property(ball, "albedo", red).unwrap();
        let scene = build_scene3d(&t);
        assert_eq!(scene.objects.len(), 2, "one surface each, no loose child");
        assert!(scene.objects.iter().all(|o| o.source == Some(body)));
        assert!(scene.objects.iter().any(|o| o.material.albedo.g == 0.0));
        // Nothing of the box is left where the ball was.
        for o in &scene.objects {
            for p in o.mesh.positions() {
                assert!(p.length() > 1.0, "{p:?}");
            }
        }
    }

    #[test]
    fn every_csg_shape_is_drawn() {
        for kind in [
            "CSGBox3D",
            "CSGSphere3D",
            "CSGCylinder3D",
            "CSGTorus3D",
            "CSGPolygon3D",
        ] {
            let mut t = SceneTree::new("Root", "Node3D").unwrap();
            let root = t.root();
            t.add_child(root, "Shape", kind).unwrap();
            assert_eq!(build_scene3d(&t).objects.len(), 1, "{kind}");
        }
        let square = ears(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(2.0, 0.0),
            Vec2::new(2.0, 2.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 2.0),
        ]);
        assert_eq!(square.len(), 3);
    }
}
