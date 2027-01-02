// SPDX-License-Identifier: MIT
//! The grips on the selected node's own geometry in the 3D view: the sides of a box, how wide and
//! tall a round shape is, how far a light or a ray reaches, the points of a path.
//!
//! As in [`crate::grips`], dragging one changes the shape itself and never the node's scale, and a
//! drag works from what the node was when it began.

use crate::bends::{Bends, Mate, Pole, MAX_POINTS};
use crate::gizmo3d::{across, along};
use orbe_collision::route;
use orbe_collision::space::{figure, has_shapes, is_shape, local_transform, sources, vector};
use orbe_collision::space::{world_transform, Figure};
use orbe_core::{Handle, Variant};
use orbe_math::{Mat4, Vec2, Vec3};
use orbe_render3d::Ray;
use orbe_scene::{Node, SceneTree};

/// The least a size, a radius or a reach is dragged down to.
const LEAST: f32 = 0.01;
/// What sizes and places go by in steps while Ctrl is held.
const STEP: f32 = 0.1;

/// Something to hold on to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    /// A side of a box, by its axis and whether it is the far one along it: the other side stays.
    Side(usize, bool),
    /// How far something reaches from the node, kept in the property of this name.
    Reach(&'static str),
    /// Half of something that grows both ways, kept whole in the property of this name.
    Half(&'static str),
    /// A place kept in the property of this name.
    Place(&'static str),
    /// A point of a path.
    Point(usize),
    /// The middle of a stretch of a path, where a point is added after this one.
    Insert(usize),
    /// A handle that bends a path beside one of its points.
    Handle(Pole),
}

/// A grip, where it is and which way it goes, in the space of its node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// What it changes.
    pub grip: Grip,
    /// Where it is.
    pub at: Vec3,
    /// The line it slides along, away from the node; `None` when it goes anywhere.
    way: Option<Vec3>,
    /// Whether it counts in units of the scene whatever the size of the node, as a light does.
    plain: bool,
}

fn number(tree: &SceneTree, h: Handle<Node>, key: &str, default: f32) -> f32 {
    orbe_collision::number(tree, h, key).unwrap_or(default)
}

/// What the node is measured as.
enum Measure {
    /// By its `size`, only along the axes that count.
    Box(Vec3, [bool; 3]),
    /// By its `radius`, and its `height` when it has one.
    Round(f32, Option<f32>),
}

fn measure(tree: &SceneTree, h: Handle<Node>) -> Option<Measure> {
    let kind = tree.node(h)?.kind();
    let size = |or| vector(tree, h, "size").unwrap_or(or);
    let round = |or, tall: bool| {
        let height = tall.then(|| number(tree, h, "height", 2.0));
        Measure::Round(number(tree, h, "radius", or), height)
    };
    let all = [true; 3];
    let own = is_shape(kind) || (has_shapes(kind) && sources(tree, h).first() == Some(&h));
    if own || kind == "ShapeCast3D" {
        return match figure(tree, h) {
            Figure::Box { half } => Some(Measure::Box(half * 2.0, all)),
            // A capsule no taller than it is wide is a ball, and can still be made taller.
            Figure::Sphere { .. } | Figure::Capsule { .. } | Figure::Cylinder { .. } => {
                let shape = tree.property(h, "shape");
                let ball = matches!(shape, Some(Variant::Str(s)) if s == "sphere");
                Some(round(0.5, !ball))
            }
            _ => None,
        };
    }
    match kind {
        "MeshInstance3D" | "SoftBody3D" => {
            let Some(Variant::Str(mesh)) = tree.property(h, "mesh") else {
                return None;
            };
            match mesh.as_str() {
                "cube" | "box" | "prism" => Some(Measure::Box(size(Vec3::ONE), all)),
                "plane" => {
                    let size = size(Vec3::new(1.0, 0.0, 1.0));
                    Some(Measure::Box(size, [true, false, true]))
                }
                "quad" => Some(Measure::Box(size(Vec3::ONE), [true, true, false])),
                "sphere" => Some(round(0.5, false)),
                "capsule" | "cylinder" | "cone" => Some(round(0.5, true)),
                _ => None,
            }
        }
        "CSGBox3D" | "GPUParticlesCollisionBox3D" | "GPUParticlesAttractorBox3D" => {
            Some(Measure::Box(size(Vec3::ONE), all))
        }
        "ReflectionProbe" => Some(Measure::Box(size(Vec3::new(20.0, 20.0, 20.0)), all)),
        "FogVolume" if matches!(tree.property(h, "shape"), Some(Variant::Int(4))) => None,
        "Decal" | "FogVolume" => Some(Measure::Box(size(Vec3::new(2.0, 2.0, 2.0)), all)),
        "AreaLight3D" => {
            let size = match tree.property(h, "area_size") {
                Some(Variant::Vec2(v)) => Vec3::new(v.x, v.y, 0.0),
                _ => Vec3::new(1.0, 1.0, 0.0),
            };
            Some(Measure::Box(size, [true, true, false]))
        }
        "CSGSphere3D" => Some(round(0.5, false)),
        "CSGCylinder3D" => Some(round(0.5, true)),
        "GPUParticlesCollisionSphere3D" | "GPUParticlesAttractorSphere3D" => {
            Some(round(1.0, false))
        }
        _ => None,
    }
}

const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];

fn part(v: Vec3, axis: usize) -> f32 {
    match axis {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

/// The grips of `node`.
pub fn grips(tree: &SceneTree, node: Handle<Node>) -> Vec<Place> {
    let mut out = Vec::new();
    let slides = |grip, at: Vec3, way| Place {
        grip,
        at,
        way: Some(way),
        plain: false,
    };
    let free = |grip, at| Place {
        grip,
        at,
        way: None,
        plain: false,
    };
    match tree.node(node).map_or("", Node::kind) {
        "OmniLight3D" => {
            let reach = number(tree, node, "omni_range", 5.0);
            // All round it, so that one of them is always in sight.
            out.extend(AXES.into_iter().flat_map(|a| [a, -a]).map(|way| Place {
                plain: true,
                ..slides(Grip::Reach("omni_range"), way * reach, way)
            }));
        }
        "SpotLight3D" => {
            let reach = number(tree, node, "spot_range", 5.0);
            out.push(Place {
                plain: true,
                ..slides(Grip::Reach("spot_range"), -Vec3::Z * reach, -Vec3::Z)
            });
        }
        "AreaLight3D" => {
            let reach = number(tree, node, "area_range", 5.0);
            out.push(Place {
                plain: true,
                ..slides(Grip::Reach("area_range"), -Vec3::Z * reach, -Vec3::Z)
            });
        }
        "ReflectionProbe" => {
            let from = vector(tree, node, "origin_offset").unwrap_or(Vec3::ZERO);
            out.push(free(Grip::Place("origin_offset"), from));
        }
        "RayCast3D" | "ShapeCast3D" => {
            let to = vector(tree, node, "target_position").unwrap_or(-Vec3::Y);
            out.push(free(Grip::Place("target_position"), to));
        }
        _ => {}
    }
    if let Some(bends) = Bends::of(tree, node).filter(|_| route::is_deep(tree, node)) {
        let points = bends.points();
        let at = points.iter().enumerate();
        out.extend(at.map(|(i, p)| free(Grip::Point(i), *p)));
        let poles = bends.poles().into_iter();
        out.extend(poles.map(|(pole, at)| free(Grip::Handle(pole), at)));
        if points.len() < MAX_POINTS {
            let closed = orbe_collision::flag(tree, node, "closed", false);
            let stretches = points.len() - usize::from(!closed);
            out.extend((0..stretches).map(|i| free(Grip::Insert(i), bends.middle(i))));
        }
    }
    match measure(tree, node) {
        Some(Measure::Box(size, counts)) => {
            for (axis, way) in AXES.into_iter().enumerate() {
                if counts.get(axis) != Some(&true) {
                    continue;
                }
                for far in [true, false] {
                    let way = if far { way } else { -way };
                    let at = way * (part(size, axis) * 0.5);
                    out.push(slides(Grip::Side(axis, far), at, way));
                }
            }
        }
        Some(Measure::Round(radius, height)) => {
            for way in [Vec3::X, -Vec3::X, Vec3::Z, -Vec3::Z] {
                out.push(slides(Grip::Reach("radius"), way * radius, way));
            }
            if let Some(height) = height {
                let at = Vec3::Y * (height * 0.5);
                out.push(slides(Grip::Half("height"), at, Vec3::Y));
            }
        }
        None => {}
    }
    out.retain(|p| p.at.is_finite());
    out
}

/// Where `place` of `node` is in the scene.
pub fn in_scene(tree: &SceneTree, node: Handle<Node>, place: &Place) -> Option<Vec3> {
    let world = world_transform(tree, node);
    let at = match (place.plain, place.way) {
        (true, Some(way)) => {
            let to = world.transform_vector(way).normalized()?;
            world.transform_point(Vec3::ZERO) + to * place.at.length()
        }
        _ => world.transform_point(place.at),
    };
    at.is_finite().then_some(at)
}

/// A drag of one grip.
#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    node: Handle<Node>,
    grip: Grip,
    /// Where the grip was in the scene, and the line it slides along or the way the plane it moves
    /// on faces.
    from: Vec3,
    line: Vec3,
    /// Where along the line the pointer was, and how long a unit of the node is there.
    start: f32,
    unit: f32,
    /// How far the grip was from the node, in units of the node.
    reach: f32,
    /// From where the pointer was on the plane to the grip.
    slack: Vec3,
    size: Vec3,
    /// Whether it is flat, and what it is measured by.
    flat: bool,
    local: Mat4,
    back: Mat4,
    /// The path whose points and handles are moved, and what the handle across does.
    bends: Option<(Bends, Mate)>,
}

/// Values for properties of the node, by name.
pub type Values = Vec<(&'static str, Variant)>;

fn stepped(v: f32) -> f32 {
    (v / STEP).round() * STEP
}

impl Drag {
    /// Takes `place` of `node` with the pointer's ray at `ray`. `None` when it cannot be moved
    /// from there: the ray runs along its line, or the node is squashed flat.
    pub fn begin(tree: &SceneTree, node: Handle<Node>, place: &Place, ray: &Ray) -> Option<Drag> {
        let world = world_transform(tree, node);
        let back = world.inverse()?;
        let from = in_scene(tree, node, place)?;
        let (line, start, unit, slack) = match place.way {
            Some(way) => {
                let arm = world.transform_vector(way);
                let line = arm.normalized()?;
                let unit = if place.plain { 1.0 } else { arm.length() };
                (line, along(from, line, ray)?, unit, Vec3::ZERO)
            }
            None => {
                // On the plane that faces who looks.
                let slack = from - across(from, ray.direction, ray)?;
                (ray.direction, 0.0, 1.0, slack)
            }
        };
        let size = match measure(tree, node) {
            Some(Measure::Box(size, _)) => size,
            _ => Vec3::ONE,
        };
        let mut bends = Bends::of(tree, node);
        let (grip, mate) = match (place.grip, bends.as_mut()) {
            (Grip::Insert(i), Some(bends)) => {
                bends.insert(i);
                (Grip::Point(i + 1), Mate::Stays)
            }
            (Grip::Handle(pole), Some(bends)) => (Grip::Handle(pole), bends.mate(pole)),
            (other, _) => (other, Mate::Stays),
        };
        Some(Drag {
            node,
            grip,
            from,
            line,
            start,
            unit,
            reach: place.at.length(),
            slack,
            size,
            flat: tree.node(node)?.kind() == "AreaLight3D",
            local: local_transform(tree, node),
            back,
            bends: bends.map(|b| (b, mate)),
        })
    }

    /// Whose grip it is.
    pub fn node(&self) -> Handle<Node> {
        self.node
    }

    /// The values to set with the pointer's ray now at `ray`, in round steps when `steps`. Empty
    /// when it gives none.
    pub fn update(&mut self, ray: &Ray, steps: bool) -> Values {
        let round = |v: f32| if steps { stepped(v) } else { v }.max(LEAST);
        // How much farther along its line the grip is, in units of the node.
        let slid = || {
            let by = (along(self.from, self.line, ray)? - self.start) / self.unit;
            by.is_finite().then_some(by)
        };
        let moved = || {
            let at = across(self.from, self.line, ray)? + self.slack;
            let at = self.back.transform_point(at);
            let place = |v| if steps { stepped(v) } else { v };
            let at = Vec3::new(place(at.x), place(at.y), place(at.z));
            at.is_finite().then_some(at)
        };
        let values = match self.grip {
            Grip::Side(axis, far) => slid().and_then(|by| {
                let way = *AXES.get(axis)?;
                let was = part(self.size, axis);
                let now = round(was + by);
                let size = self.size + way * (now - was);
                // The other side stays, so the middle goes half as far.
                let aside = (now - was) * if far { 0.5 } else { -0.5 };
                let middle = self.local.transform_point(way * aside);
                let size = if self.flat {
                    ("area_size", Variant::Vec2(Vec2::new(size.x, size.y)))
                } else {
                    ("size", Variant::Vec3(size))
                };
                Some(vec![size, ("position", Variant::Vec3(middle))])
            }),
            Grip::Reach(key) => slid().map(|by| vec![(key, float(round(self.reach + by)))]),
            Grip::Half(key) => slid().map(|by| vec![(key, float(round((self.reach + by) * 2.0)))]),
            Grip::Place(key) => moved().map(|at| vec![(key, Variant::Vec3(at))]),
            Grip::Point(_) | Grip::Handle(_) => moved().and_then(|at| {
                let (bends, mate) = self.bends.as_mut()?;
                match self.grip {
                    Grip::Handle(pole) => bends.pull(pole, at, *mate),
                    Grip::Point(i) => bends.place(i, at),
                    _ => {}
                }
                Some(bends.values())
            }),
            Grip::Insert(_) => None,
        };
        values.unwrap_or_default()
    }
}

fn float(n: f32) -> Variant {
    Variant::Float(f64::from(n))
}

impl Place {
    /// What is held with Alt down: a point gives its handles, a handle moves without its mate.
    pub fn apart(self, tree: &SceneTree, node: Handle<Node>) -> Place {
        let grip = match (self.grip, Bends::of(tree, node)) {
            (Grip::Point(i), Some(bends)) => Grip::Handle(bends.out_of(i)),
            (Grip::Handle(pole), _) => Grip::Handle(Pole {
                alone: true,
                ..pole
            }),
            (other, _) => other,
        };
        Place { grip, ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(line: &str) -> (SceneTree, Handle<Node>) {
        let text = format!("orbe_scene 1\nnode \"W\" \"Node3D\"\n{line}\n");
        let tree = SceneTree::from_text(&text).unwrap();
        let node = tree.find(tree.root(), "N").unwrap();
        (tree, node)
    }

    /// A ray straight at `at` from ten units away along z.
    fn ray(x: f32, y: f32) -> Ray {
        Ray {
            origin: Vec3::new(x, y, 10.0),
            direction: -Vec3::Z,
        }
    }

    fn grip(tree: &SceneTree, node: Handle<Node>, grip: Grip) -> Place {
        let all = grips(tree, node);
        *all.iter().find(|p| p.grip == grip).unwrap()
    }

    fn near(v: Option<&Variant>, want: Vec3) {
        match v {
            Some(Variant::Vec3(v)) => assert!((*v - want).length() < 1e-4, "{v:?} {want:?}"),
            other => panic!("{other:?}"),
        }
    }

    fn drag(tree: &mut SceneTree, node: Handle<Node>, which: Grip, to: &Ray, steps: bool) {
        let place = grip(tree, node, which);
        let from = in_scene(tree, node, &place).unwrap();
        let mut d = Drag::begin(tree, node, &place, &ray(from.x, from.y)).unwrap();
        for (key, value) in d.update(to, steps) {
            tree.set_property(node, key, value).unwrap();
        }
    }

    #[test]
    fn a_side_of_a_box_is_pulled_and_the_other_stays() {
        let (mut t, n) = scene(
            "node \"N\" \"CollisionShape3D\" parent \".\"\nposition = vec3(1, 0, 0)\n\
             scale = vec3(2, 2, 2)\nsize = vec3(1, 1, 1)",
        );
        // Its sides are at 0 and 2: the right one goes to 4.
        drag(&mut t, n, Grip::Side(0, true), &ray(4.0, 0.0), false);
        near(t.property(n, "size"), Vec3::new(2.0, 1.0, 1.0));
        near(t.property(n, "position"), Vec3::new(2.0, 0.0, 0.0));
        // The left one, to -1.
        drag(&mut t, n, Grip::Side(0, false), &ray(-1.0, 0.0), false);
        near(t.property(n, "size"), Vec3::new(2.5, 1.0, 1.0));
        near(t.property(n, "position"), Vec3::new(1.5, 0.0, 0.0));
        // Past the other side it is thin, never negative.
        drag(&mut t, n, Grip::Side(0, true), &ray(-50.0, 0.0), false);
        near(t.property(n, "size"), Vec3::new(LEAST, 1.0, 1.0));
    }

    #[test]
    fn round_shapes_are_made_wider_and_taller() {
        let (mut t, n) = scene(
            "node \"N\" \"CollisionShape3D\" parent \".\"\nshape = \"capsule\"\nradius = 0.5\n\
             height = 2.0",
        );
        drag(&mut t, n, Grip::Reach("radius"), &ray(0.83, 0.0), true);
        drag(&mut t, n, Grip::Half("height"), &ray(0.0, 1.5), false);
        assert!((number(&t, n, "radius", 0.0) - 0.8).abs() < 1e-4);
        assert!((number(&t, n, "height", 0.0) - 3.0).abs() < 1e-4);
    }

    #[test]
    fn a_light_reaches_as_far_whatever_its_size() {
        let (mut t, n) = scene(
            "node \"N\" \"OmniLight3D\" parent \".\"\nscale = vec3(3, 3, 3)\nomni_range = 4.0",
        );
        let place = grip(&t, n, Grip::Reach("omni_range"));
        near(
            in_scene(&t, n, &place).map(Variant::Vec3).as_ref(),
            Vec3::X * 4.0,
        );
        drag(&mut t, n, Grip::Reach("omni_range"), &ray(6.0, 0.0), false);
        assert!((number(&t, n, "omni_range", 0.0) - 6.0).abs() < 1e-4);
    }

    #[test]
    fn a_light_panel_is_stretched_by_its_sides() {
        let (mut t, n) = scene("node \"N\" \"AreaLight3D\" parent \".\"");
        assert_eq!(grips(&t, n).len(), 5);
        drag(&mut t, n, Grip::Side(0, true), &ray(2.5, 0.0), false);
        let size = Variant::Vec2(Vec2::new(3.0, 1.0));
        assert_eq!(t.property(n, "area_size"), Some(&size));
        near(t.property(n, "position"), Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(t.property(n, "size"), None);
    }

    #[test]
    fn the_room_of_a_probe_and_where_it_looks_from_are_dragged() {
        let (mut t, n) = scene("node \"N\" \"ReflectionProbe\" parent \".\"");
        assert_eq!(grips(&t, n).len(), 7);
        let from = Grip::Place("origin_offset");
        drag(&mut t, n, from, &ray(1.0, 2.0), false);
        near(t.property(n, "origin_offset"), Vec3::new(1.0, 2.0, 0.0));
        drag(&mut t, n, Grip::Side(0, true), &ray(14.0, 0.0), true);
        near(t.property(n, "size"), Vec3::new(24.0, 20.0, 20.0));
    }

    #[test]
    fn points_of_a_path_are_moved_added_and_taken_away() {
        let (mut t, n) =
            scene("node \"N\" \"Path3D\" parent \".\"\npoints = [vec3(0, 0, 0), vec3(4, 0, 0)]");
        drag(&mut t, n, Grip::Point(1), &ray(4.0, 2.0), false);
        drag(&mut t, n, Grip::Insert(0), &ray(1.0, 3.0), false);
        let points = route::places(&t, n, "points");
        assert_eq!(points.len(), 3);
        assert!((points[1] - Vec3::new(1.0, 3.0, 0.0)).length() < 1e-4);
        assert!((points[2] - Vec3::new(4.0, 2.0, 0.0)).length() < 1e-4);
        for (key, value) in crate::grips::without(&t, n, 1).unwrap() {
            t.set_property(n, key, value).unwrap();
        }
        assert_eq!(route::places(&t, n, "points").len(), 2);
        assert!(crate::grips::without(&t, n, 0).is_none());
    }

    #[test]
    fn a_point_of_a_path_gives_its_handles_with_alt() {
        let (mut t, n) =
            scene("node \"N\" \"Path3D\" parent \".\"\npoints = [vec3(0, 0, 0), vec3(4, 0, 0)]");
        let place = grip(&t, n, Grip::Point(1)).apart(&t, n);
        let mut d = Drag::begin(&t, n, &place, &ray(4.0, 0.0)).unwrap();
        for (key, value) in d.update(&ray(4.0, 3.0), false) {
            t.set_property(n, key, value).unwrap();
        }
        let handles = route::places(&t, n, "handles");
        assert!((handles[2] - Vec3::Y * 3.0).length() < 1e-4, "{handles:?}");
        assert!((handles[3] + Vec3::Y * 3.0).length() < 1e-4);
        // Only the one the path comes in by is there to hold, since it ends there.
        let poles = grips(&t, n);
        let poles = poles.iter().filter(|p| matches!(p.grip, Grip::Handle(_)));
        assert_eq!(poles.count(), 1);
    }

    #[test]
    fn meshes_have_only_the_sides_they_have() {
        let count = |mesh: &str| {
            let line = format!("node \"N\" \"MeshInstance3D\" parent \".\"\nmesh = \"{mesh}\"");
            let (t, n) = scene(&line);
            grips(&t, n).len()
        };
        assert_eq!(count("cube"), 6);
        assert_eq!(count("plane"), 4);
        assert_eq!(count("quad"), 4);
        assert_eq!(count("sphere"), 4);
        assert_eq!(count("cylinder"), 5);
        assert_eq!(count("res://hero.glb"), 0);
    }

    #[test]
    fn what_cannot_be_dragged_is_left_alone() {
        let (t, n) = scene("node \"N\" \"CSGBox3D\" parent \".\"\nscale = vec3(0, 1, 1)");
        let place = grip(&t, n, Grip::Side(1, true));
        assert!(Drag::begin(&t, n, &place, &ray(0.0, 0.5)).is_none());
        let (t, n) = scene("node \"N\" \"CSGBox3D\" parent \".\"");
        // Straight along the line it slides on.
        let place = grip(&t, n, Grip::Side(2, true));
        assert!(Drag::begin(&t, n, &place, &ray(0.0, 0.0)).is_none());
        let place = grip(&t, n, Grip::Side(0, true));
        let mut d = Drag::begin(&t, n, &place, &ray(0.5, 0.0)).unwrap();
        assert!(d.update(&ray(f32::NAN, 0.0), false).is_empty());
    }
}
