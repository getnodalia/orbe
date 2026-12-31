// SPDX-License-Identifier: MIT
//! The 2D side of the game's physics: how flat nodes are put in `orbe-physics`.

use crate::bodies::{bits, STEP};
use crate::space::{readers, shared, Found, Motion, Space, Walked, Wrong};
use orbe_collision::{
    digest, fingerprint, flag, nearest_turn as nearest, number, pieces, put, vector,
    world_transform, Pose,
};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_physics::{
    gap, BodyDef, BodyId, BodyKind, JointDef, JointId, JointKind, Piece, Placed, Shape, World,
};
use orbe_scene::{Node, SceneTree};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

const GRAVITY: Vec2 = Vec2 { x: 0.0, y: 980.0 };

/// The static boxes of one solid tile layer.
pub(crate) struct Tiles {
    node: Handle<Node>,
    key: u64,
    bodies: Vec<BodyId>,
}

/// Everything within the shapes of a node.
pub(crate) struct Region {
    shapes: Vec<Placed>,
    /// What all of them are within.
    least: Vec2,
    most: Vec2,
}

impl Region {
    /// The shapes with the box around all of them; none without shapes.
    fn around(shapes: Vec<Placed>) -> Option<Region> {
        let mut bounds = shapes.iter().map(Placed::bounds);
        let (mut least, mut most) = bounds.next()?;
        for (lo, hi) in bounds {
            least = Vec2::new(least.x.min(lo.x), least.y.min(lo.y));
            most = Vec2::new(most.x.max(hi.x), most.y.max(hi.y));
        }
        (least.is_finite() && most.is_finite()).then_some(Region {
            shapes,
            least,
            most,
        })
    }
}

/// Whether `h` is a tile layer that blocks bodies.
fn solid(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.node(h).is_some_and(|n| orbe_tiles::is_layer(n.kind()))
        && matches!(tree.property(h, "solid"), Some(Variant::Bool(true)))
}

/// Where `h` is in the scene's space: the sum of `position` up the tree.
fn origin(tree: &SceneTree, h: Handle<Node>) -> Vec2 {
    let mut at = Some(h);
    let mut sum = Vec2::ZERO;
    for _ in 0..1024 {
        let Some(n) = at else { break };
        if let Some(p) = vector(tree, n, "position").filter(|p| p.is_finite()) {
            sum = sum + p;
        }
        at = tree.node(n).and_then(Node::parent);
    }
    sum
}

readers!(orbe_physics, Vec2, Vec2::new(0.0, -1.0));

fn definition(tree: &SceneTree, h: Handle<Node>, kind: BodyKind, at: Pose) -> BodyDef {
    let mut def = BodyDef::of(kind, pieces(tree, h), at.position);
    def.angle = at.angle;
    def.upright = flag(tree, h, "lock_rotation", false);
    if number(tree, h, "center_of_mass_mode") == Some(1.0) {
        def.middle = vector(tree, h, "center_of_mass");
    }
    def
}

fn motor(tree: &SceneTree, h: Handle<Node>) -> Option<f32> {
    flag(tree, h, "motor_enabled", false)
        .then(|| number(tree, h, "motor_target_velocity").unwrap_or(0.0))
}

fn kind_of(tree: &SceneTree, h: Handle<Node>) -> Option<JointKind> {
    let world = world_transform(tree, h);
    let at = world.origin;
    let set = |key: &str, default: f32| number(tree, h, key).unwrap_or(default);
    let down = |by: f32| world.apply(Vec2::new(0.0, by));
    Some(match tree.node(h)?.kind() {
        "PinJoint2D" => JointKind::Pin {
            at,
            softness: set("softness", 0.0),
            limits: flag(tree, h, "angular_limit_enabled", false).then(|| {
                (
                    set("angular_limit_lower", 0.0),
                    set("angular_limit_upper", 0.0),
                )
            }),
            motor: motor(tree, h),
        },
        "DampedSpringJoint2D" => {
            let to = down(set("length", 50.0));
            let rest = set("rest_length", 0.0);
            JointKind::Spring {
                from: at,
                to,
                rest: if rest == 0.0 {
                    (to - at).length()
                } else {
                    rest
                },
                stiffness: set("stiffness", 20.0),
                damping: set("damping", 1.0),
            }
        }
        "GrooveJoint2D" => JointKind::Groove {
            from: at,
            to: down(set("length", 50.0)),
            at: down(set("initial_offset", 25.0)),
        },
        _ => return None,
    })
}

impl Space for World {
    shared!(orbe_physics, Vec2, angle);

    type Spin = f32;
    type Pose = Pose;
    type Region = Region;
    type Extra = Vec<Tiles>;

    const ENDING: &'static str = "2D";
    const MADE_FROM: &'static [&'static str] = &[
        "mass",
        "density",
        "center_of_mass",
        "center_of_mass_mode",
        "lock_rotation",
    ];

    fn spin(tree: &SceneTree, h: Handle<Node>, key: &str) -> f32 {
        number(tree, h, key)
            .filter(|w| w.is_finite())
            .unwrap_or(0.0)
    }

    fn spin_value(spin: f32) -> Variant {
        Variant::Float(f64::from(spin))
    }

    fn point(tree: &SceneTree, h: Handle<Node>, local: Self::Vector) -> Self::Vector {
        world_transform(tree, h).apply(local)
    }

    fn pose(tree: &SceneTree, h: Handle<Node>) -> Option<Pose> {
        Pose::of(world_transform(tree, h))
    }

    /// Brings the boxes of the solid tile layers up to date.
    fn sync_extra(
        &mut self,
        tiles: &mut Vec<Tiles>,
        owners: &mut HashMap<BodyId, Handle<Node>>,
        tree: &SceneTree,
        nodes: &[Handle<Node>],
    ) -> Wrong {
        let mut wrong = Wrong::new();
        let mut clear = |bodies: &[BodyId]| {
            for b in bodies {
                self.remove_body(*b);
                owners.remove(b);
            }
        };
        tiles.retain(|t| {
            let alive = solid(tree, t.node);
            if !alive {
                clear(&t.bodies);
            }
            alive
        });
        for &h in nodes {
            if !solid(tree, h) {
                continue;
            }
            let size = orbe_tiles::tile_size(tree, h);
            let origin = origin(tree, h);
            let cells = orbe_tiles::cells(tree, h);
            let mut hasher = DefaultHasher::new();
            for v in [size.x, size.y, origin.x, origin.y] {
                v.to_bits().hash(&mut hasher);
            }
            cells.keys().for_each(|c| c.hash(&mut hasher));
            let traits = traits(tree, h);
            (traits.layer, traits.mask).hash(&mut hasher);
            let key = hasher.finish();
            let at = tiles.iter().position(|t| t.node == h);
            if at.and_then(|i| tiles.get(i)).is_some_and(|t| t.key == key) {
                continue;
            }
            if let Some(i) = at {
                for b in tiles.swap_remove(i).bodies {
                    self.remove_body(b);
                    owners.remove(&b);
                }
            }
            let mut bodies = Vec::new();
            for block in orbe_tiles::blocks(&cells) {
                let half = Vec2::new(block.w as f32 * size.x * 0.5, block.h as f32 * size.y * 0.5);
                let centre = Vec2::new(
                    origin.x + block.x as f32 * size.x + half.x,
                    origin.y + block.y as f32 * size.y + half.y,
                );
                let mut def = BodyDef::new(BodyKind::Static, Shape::Box { half }, centre);
                def.traits.layer = traits.layer;
                def.traits.mask = traits.mask;
                match self.add_body(def) {
                    Ok(body) => {
                        owners.insert(body, h);
                        bodies.push(body);
                    }
                    Err(e) => {
                        wrong.push((h, e.to_string()));
                        break;
                    }
                }
            }
            tiles.push(Tiles {
                node: h,
                key,
                bodies,
            });
        }
        wrong
    }

    fn is_joint(kind: &str) -> bool {
        matches!(kind, "PinJoint2D" | "DampedSpringJoint2D" | "GrooveJoint2D")
    }

    fn joint_print(tree: &SceneTree, h: Handle<Node>, hasher: &mut DefaultHasher) {
        for key in [
            "disable_collision",
            "softness",
            "angular_limit_enabled",
            "angular_limit_lower",
            "angular_limit_upper",
            "length",
            "rest_length",
            "stiffness",
            "damping",
            "initial_offset",
        ] {
            digest(tree.property(h, key), hasher);
        }
    }

    fn tie(
        &mut self,
        tree: &SceneTree,
        h: Handle<Node>,
        a: Option<BodyId>,
        b: Option<BodyId>,
    ) -> Result<JointId, String> {
        let kind = kind_of(tree, h).ok_or("it is not a joint")?;
        let collide = !flag(tree, h, "disable_collision", true);
        self.add_joint(JointDef {
            kind,
            a,
            b,
            collide,
        })
        .map_err(|e| e.to_string())
    }

    fn drive_joint(&mut self, joint: JointId, tree: &SceneTree, h: Handle<Node>) {
        self.drive(joint, motor(tree, h));
    }

    fn region(tree: &SceneTree, h: Handle<Node>) -> Option<Region> {
        let at = Self::pose(tree, h)?;
        let shapes: Vec<Placed> = pieces(tree, h)
            .iter()
            .filter(|p| p.valid())
            .map(|p| Placed::new(p, at.position, at.angle))
            .collect();
        Region::around(shapes)
    }

    fn solid_region(tree: &SceneTree, h: Handle<Node>) -> Option<Region> {
        if !solid(tree, h) {
            return None;
        }
        let size = orbe_tiles::tile_size(tree, h);
        let origin = origin(tree, h);
        let shapes = orbe_tiles::blocks(&orbe_tiles::cells(tree, h))
            .iter()
            .map(|block| {
                let half = Vec2::new(block.w as f32 * size.x * 0.5, block.h as f32 * size.y * 0.5);
                let centre = Vec2::new(
                    origin.x + block.x as f32 * size.x + half.x,
                    origin.y + block.y as f32 * size.y + half.y,
                );
                Placed::new(&Piece::from(Shape::Box { half }), centre, 0.0)
            })
            .collect();
        Region::around(shapes)
    }

    fn overlap(a: &Region, b: &Region) -> bool {
        let near = a.least.x <= b.most.x
            && b.least.x <= a.most.x
            && a.least.y <= b.most.y
            && b.least.y <= a.most.y;
        near && a.shapes.iter().any(|p| {
            b.shapes
                .iter()
                .any(|q| gap(p, q).is_some_and(|g| g.distance <= 0.0))
        })
    }

    fn look(
        &self,
        tree: &SceneTree,
        h: Handle<Node>,
        shape: bool,
        mask: u32,
        skip: &[BodyId],
    ) -> Option<Found<Self>> {
        let world = world_transform(tree, h);
        let target = vector(tree, h, "target_position").unwrap_or(Vec2::new(0.0, 50.0));
        if !shape {
            return Space::ray(self, world.origin, world.apply(target), mask, skip);
        }
        let at = Pose::of(world)?;
        let way = world.apply_vector(target);
        self.cast(&pieces(tree, h), at.position, at.angle, way, mask, skip)
            .map(found)
    }
}
