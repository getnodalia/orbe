// SPDX-License-Identifier: MIT
//! Solid geometry out of closed triangle meshes: union, intersection and subtraction, worked out
//! by cutting each solid's faces with the planes of the other (binary space partitioning).
//! The trees are walked with lists of their own, so a deep solid cannot run out of stack.

/// How far from a plane a corner may be and still lie on it.
const ON: f64 = 1.0e-5;
/// Most faces the pieces of one operation may come to.
const MOST_FACES: usize = 60_000;
/// Most faces looked at while one operation runs.
const MOST_WORK: usize = 4_000_000;

pub(crate) type V3 = [f64; 3];

pub(crate) fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn mix(a: V3, b: V3, t: f64) -> V3 {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// A corner: where it is and which way the surface faces there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Corner {
    pub at: V3,
    pub normal: V3,
}

/// The points `p` with `dot(normal, p) == distance`.
#[derive(Clone, Copy, Debug)]
struct Plane {
    normal: V3,
    distance: f64,
}

/// A flat convex face, wound counter-clockwise from outside.
#[derive(Clone, Debug)]
pub(crate) struct Face {
    pub corners: Vec<Corner>,
    /// Which surface it wears.
    pub surface: u16,
    plane: Plane,
}

impl Face {
    /// `None` for a face with no area.
    pub(crate) fn new(corners: Vec<Corner>, surface: u16) -> Option<Face> {
        let first = corners.first()?.at;
        // Newell's sum, sound whichever corners happen to be in a line.
        let mut n = [0.0; 3];
        for (a, b) in corners.iter().zip(corners.iter().cycle().skip(1)) {
            let c = cross(sub(a.at, first), sub(b.at, first));
            n = [n[0] + c[0], n[1] + c[1], n[2] + c[2]];
        }
        let length = dot(n, n).sqrt();
        if corners.len() < 3 || !length.is_finite() || length < 1.0e-12 {
            return None;
        }
        let normal = [n[0] / length, n[1] / length, n[2] / length];
        Some(Face {
            plane: Plane {
                normal,
                distance: dot(normal, first),
            },
            corners,
            surface,
        })
    }

    /// Makes the face look the other way.
    pub(crate) fn turn_over(&mut self) {
        self.flip();
    }

    fn flip(&mut self) {
        self.corners.reverse();
        for c in &mut self.corners {
            c.normal = [-c.normal[0], -c.normal[1], -c.normal[2]];
        }
        let n = self.plane.normal;
        self.plane = Plane {
            normal: [-n[0], -n[1], -n[2]],
            distance: -self.plane.distance,
        };
    }
}

/// Where the pieces of a face go when a plane cuts it.
#[derive(Default)]
struct Sides {
    with: Vec<Face>,
    against: Vec<Face>,
    front: Vec<Face>,
    back: Vec<Face>,
}

fn split(plane: Plane, face: Face, out: &mut Sides) {
    let away: Vec<f64> = face
        .corners
        .iter()
        .map(|c| dot(plane.normal, c.at) - plane.distance)
        .collect();
    let ahead = away.iter().any(|&d| d > ON);
    let behind = away.iter().any(|&d| d < -ON);
    match (ahead, behind) {
        (false, false) if dot(plane.normal, face.plane.normal) > 0.0 => out.with.push(face),
        (false, false) => out.against.push(face),
        (true, false) => out.front.push(face),
        (false, true) => out.back.push(face),
        (true, true) => {
            let (mut f, mut b) = (Vec::new(), Vec::new());
            let pairs = face.corners.iter().zip(&away);
            let nexts = face.corners.iter().zip(&away).cycle().skip(1);
            for ((a, &da), (c, &dc)) in pairs.zip(nexts) {
                if da >= -ON {
                    f.push(*a);
                }
                if da <= ON {
                    b.push(*a);
                }
                if (da > ON && dc < -ON) || (da < -ON && dc > ON) {
                    let t = da / (da - dc);
                    let middle = Corner {
                        at: mix(a.at, c.at, t),
                        normal: mix(a.normal, c.normal, t),
                    };
                    f.push(middle);
                    b.push(middle);
                }
            }
            // A piece keeps the plane of the face it was cut from.
            for (corners, to) in [(f, &mut out.front), (b, &mut out.back)] {
                if corners.len() >= 3 {
                    to.push(Face {
                        corners,
                        surface: face.surface,
                        plane: face.plane,
                    });
                }
            }
        }
    }
}

#[derive(Default)]
struct Node {
    plane: Option<Plane>,
    faces: Vec<Face>,
    front: Option<usize>,
    back: Option<usize>,
}

/// A solid as a tree of planes. The first node is its root.
struct Tree {
    nodes: Vec<Node>,
    work: usize,
}

impl Tree {
    fn of(faces: Vec<Face>) -> Option<Tree> {
        let mut tree = Tree {
            nodes: vec![Node::default()],
            work: 0,
        };
        tree.add(faces)?;
        Some(tree)
    }

    fn spend(&mut self, faces: usize) -> Option<()> {
        self.work = self.work.saturating_add(faces);
        (self.work <= MOST_WORK).then_some(())
    }

    fn add(&mut self, faces: Vec<Face>) -> Option<()> {
        let mut todo = vec![(0, faces)];
        let mut held = 0usize;
        while let Some((i, faces)) = todo.pop() {
            self.spend(faces.len())?;
            let Some(first) = faces.first() else { continue };
            let node = self.nodes.get_mut(i)?;
            let plane = *node.plane.get_or_insert(first.plane);
            let mut sides = Sides::default();
            for face in faces {
                split(plane, face, &mut sides);
            }
            node.faces.append(&mut sides.with);
            node.faces.append(&mut sides.against);
            held = node.faces.len().saturating_add(held);
            if held > MOST_FACES {
                return None;
            }
            for (list, front) in [(sides.front, true), (sides.back, false)] {
                if list.is_empty() {
                    continue;
                }
                let next = self.nodes.len();
                let node = self.nodes.get_mut(i)?;
                let slot = if front {
                    &mut node.front
                } else {
                    &mut node.back
                };
                let child = *slot.get_or_insert(next);
                if child == next {
                    self.nodes.push(Node::default());
                }
                todo.push((child, list));
            }
        }
        Some(())
    }

    /// Turns the solid inside out.
    fn invert(&mut self) {
        for node in &mut self.nodes {
            node.faces.iter_mut().for_each(Face::flip);
            if let Some(p) = &mut node.plane {
                *p = Plane {
                    normal: [-p.normal[0], -p.normal[1], -p.normal[2]],
                    distance: -p.distance,
                };
            }
            std::mem::swap(&mut node.front, &mut node.back);
        }
    }

    /// The parts of `faces` that lie outside this solid.
    fn clip(&mut self, faces: Vec<Face>) -> Option<Vec<Face>> {
        let mut kept = Vec::new();
        let mut todo = vec![(0, faces)];
        while let Some((i, faces)) = todo.pop() {
            self.spend(faces.len())?;
            let node = self.nodes.get(i)?;
            let Some(plane) = node.plane else {
                kept.extend(faces);
                continue;
            };
            let mut sides = Sides::default();
            for face in faces {
                split(plane, face, &mut sides);
            }
            let mut front = sides.front;
            front.append(&mut sides.with);
            let mut back = sides.back;
            back.append(&mut sides.against);
            match node.front {
                Some(child) => todo.push((child, front)),
                None => kept.append(&mut front),
            }
            // Behind the last plane of a branch is inside the solid.
            if let Some(child) = node.back {
                todo.push((child, back));
            }
            if kept.len() > MOST_FACES {
                return None;
            }
        }
        Some(kept)
    }

    /// Takes away the parts of this solid's faces that are inside `other`.
    fn clip_to(&mut self, other: &mut Tree) -> Option<()> {
        for node in &mut self.nodes {
            node.faces = other.clip(std::mem::take(&mut node.faces))?;
        }
        Some(())
    }

    fn all(self) -> Vec<Face> {
        self.nodes.into_iter().flat_map(|n| n.faces).collect()
    }
}

/// How a solid joins the one before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Operation {
    Union,
    Intersection,
    Subtraction,
}

/// `a` and `b` as one solid. `None` when they are too intricate to work out.
pub(crate) fn combine(a: Vec<Face>, b: Vec<Face>, operation: Operation) -> Option<Vec<Face>> {
    if a.is_empty() || b.is_empty() {
        return Some(match operation {
            Operation::Union if a.is_empty() => b,
            Operation::Union | Operation::Subtraction => a,
            Operation::Intersection => Vec::new(),
        });
    }
    let (mut a, mut b) = (Tree::of(a)?, Tree::of(b)?);
    match operation {
        Operation::Union => {
            a.clip_to(&mut b)?;
            b.clip_to(&mut a)?;
            b.invert();
            b.clip_to(&mut a)?;
            b.invert();
            a.add(b.all())?;
        }
        Operation::Subtraction => {
            a.invert();
            a.clip_to(&mut b)?;
            b.clip_to(&mut a)?;
            b.invert();
            b.clip_to(&mut a)?;
            b.invert();
            a.add(b.all())?;
            a.invert();
        }
        Operation::Intersection => {
            a.invert();
            b.clip_to(&mut a)?;
            b.invert();
            a.clip_to(&mut b)?;
            b.clip_to(&mut a)?;
            a.add(b.all())?;
            a.invert();
        }
    }
    Some(a.all())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(low: f64, high: f64) -> Vec<Face> {
        let p = |x: usize, y: usize, z: usize| {
            let side = |i: usize| if i == 0 { low } else { high };
            [side(x), side(y), side(z)]
        };
        let quads = [
            [p(1, 0, 0), p(1, 1, 0), p(1, 1, 1), p(1, 0, 1)],
            [p(0, 0, 0), p(0, 0, 1), p(0, 1, 1), p(0, 1, 0)],
            [p(0, 1, 0), p(0, 1, 1), p(1, 1, 1), p(1, 1, 0)],
            [p(0, 0, 0), p(1, 0, 0), p(1, 0, 1), p(0, 0, 1)],
            [p(0, 0, 1), p(1, 0, 1), p(1, 1, 1), p(0, 1, 1)],
            [p(0, 0, 0), p(0, 1, 0), p(1, 1, 0), p(1, 0, 0)],
        ];
        quads
            .into_iter()
            .filter_map(|q| {
                let corners = q.map(|at| Corner {
                    at,
                    normal: [0.0, 0.0, 1.0],
                });
                Face::new(corners.to_vec(), 0)
            })
            .collect()
    }

    /// The volume a closed surface holds.
    fn volume(faces: &[Face]) -> f64 {
        let mut six = 0.0;
        for f in faces {
            let Some(a) = f.corners.first() else { continue };
            for pair in f.corners.windows(2).skip(1) {
                if let [b, c] = pair {
                    six += dot(a.at, cross(b.at, c.at));
                }
            }
        }
        six / 6.0
    }

    #[test]
    fn two_cubes_join_cross_and_take_away() {
        let go = |op| volume(&combine(cube(0.0, 2.0), cube(1.0, 3.0), op).unwrap());
        assert!((go(Operation::Union) - 15.0).abs() < 1.0e-6);
        assert!((go(Operation::Intersection) - 1.0).abs() < 1.0e-6);
        assert!((go(Operation::Subtraction) - 7.0).abs() < 1.0e-6);
    }

    #[test]
    fn a_hole_through_and_a_cube_inside() {
        let through = combine(cube(0.0, 2.0), cube(0.5, 1.5), Operation::Subtraction).unwrap();
        assert!((volume(&through) - 7.0).abs() < 1.0e-6);
        let apart = combine(cube(0.0, 1.0), cube(2.0, 3.0), Operation::Intersection).unwrap();
        assert!(volume(&apart).abs() < 1.0e-9);
    }
}
