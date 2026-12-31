// SPDX-License-Identifier: MIT
//! The nodes under a model that move its bones on top of what its animations do: `TwoBoneIK3D`
//! takes a hand to a node or a foot to the ground, and `LookAtModifier3D` turns a head to a node.
//!
//! These are worked out from the scene as it stands, with nothing kept from one picture to the
//! next, so the editor shows what the game does. The bones that swing come last (`spring`).

use crate::land::Land;
use crate::scene::{bone_place, float, string_of};
use crate::spring::{Body, SWING};
use crate::{Model3d, Models};
use orbe_collision::space::local_transform;
use orbe_core::{Handle, Variant};
use orbe_gltf::{Aim, End, Reach, Rig};
use orbe_math::{Mat4, Quat, Vec3};
use orbe_physics3d::Still;
use orbe_scene::{Node, SceneTree};

/// The node that takes a hand or a foot somewhere.
pub(crate) const LIMB: &str = "TwoBoneIK3D";
/// The node that turns a head to something.
pub(crate) const LOOK: &str = "LookAtModifier3D";
/// Most nodes of a model that move its bones.
const MOST: usize = 32;
/// Most nodes one inside another that are followed up to the scene.
const DEEP: usize = 512;
/// The ground a foot feels around it, as a share of the length of its leg.
const FOOT: f32 = 0.08;
/// How steep the ground may be for a foot to lie flat on it.
const STEEP: f32 = 0.7;

fn on(tree: &SceneTree, h: Handle<Node>, key: &str, or: bool) -> bool {
    match tree.property(h, key) {
        Some(Variant::Bool(on)) => *on,
        _ => or,
    }
}

/// How much of a node is done; nothing when it is off.
fn amount(tree: &SceneTree, h: Handle<Node>) -> f32 {
    let share = float(tree, h, "influence").unwrap_or(1.0);
    if on(tree, h, "active", true) && share.is_finite() {
        share.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// The nodes under the model `h` that move its bones, with the bone and how much each does.
fn movers(tree: &SceneTree, h: Handle<Node>, rig: &Rig) -> Vec<(Handle<Node>, usize, f32)> {
    let children = tree.node(h).map_or(&[][..], Node::children);
    let all = children.iter().filter_map(|&c| {
        let share = matches!(tree.node(c)?.kind(), LIMB | LOOK | SWING).then(|| amount(tree, c))?;
        let bone = rig.node_named(string_of(tree, c, "bone_name")?)?;
        (share > 0.0).then_some((c, bone, share))
    });
    all.take(MOST).collect()
}

/// The model a node moves the bones of, as it is being posed.
struct Posed<'a> {
    tree: &'a SceneTree,
    models: &'a Models,
    land: &'a Land,
    /// The node that draws the model.
    h: Handle<Node>,
    rig: &'a Rig,
    worlds: Vec<Mat4>,
    /// Which way it faces at rest.
    front: Vec3,
    /// From the space of the model to the scene's, and back.
    out: Mat4,
    back: Mat4,
}

/// Where the node `h` is in the scene. One held by a bone of `posed` is where the bone is now.
fn place(
    (tree, models, land): (&SceneTree, &Models, &Land),
    mut h: Handle<Node>,
    posed: Option<&Posed<'_>>,
) -> Mat4 {
    let mut world = Mat4::IDENTITY;
    for _ in 0..DEEP {
        let up = tree.node(h).and_then(Node::parent);
        let own = posed.filter(|p| up == Some(p.h)).and_then(|p| {
            (tree.node(h)?.kind() == "BoneAttachment3D").then_some(())?;
            let bone = p.rig.node_named(string_of(tree, h, "bone_name")?)?;
            p.worlds.get(bone).copied()
        });
        let local = own
            .or_else(|| bone_place(tree, h, models, land))
            .unwrap_or_else(|| local_transform(tree, h));
        world = local * world;
        let Some(up) = up else { break };
        h = up;
    }
    world
}

/// The ground around a place.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ground {
    height: f32,
    /// How much it rises along x and z; flat over the edge of a step.
    slope: (f32, f32),
    /// How much of the place has ground, from `0` to `1`.
    share: f32,
}

/// The ground less than `reach` above or below `at`, felt `radius` around it. It is asked for at
/// places of the scene that stay as `at` moves, each counting more the nearer it is, so the answer
/// never jumps: not even over the edge of a step.
fn ground(still: &Still, at: Vec3, radius: f32, reach: f32) -> Option<Ground> {
    let step = radius / 2.0;
    if !(at.is_finite() && step > 1e-4 && reach > 0.0 && reach.is_finite()) {
        return None;
    }
    let first = |v: f32| ((v - radius) / step).ceil();
    let mut met: Vec<(f32, f32, f32, f32)> = Vec::new();
    let mut asked = 0.0;
    for (i, j) in (0..6).flat_map(|i| (0..6).map(move |j| (i as f32, j as f32))) {
        let (x, z) = ((first(at.x) + i) * step, (first(at.z) + j) * step);
        let (dx, dz) = (x - at.x, z - at.z);
        let near = 1.0 - (dx * dx + dz * dz) / (radius * radius);
        if near <= 0.0 {
            continue;
        }
        let weight = near * near;
        asked += weight;
        let from = Vec3::new(x, at.y + reach, z);
        let ball = step * 0.25;
        let bump = still.bump(from, Vec3::new(x, at.y - reach, z), ball);
        // One that starts inside something is under a floor or in a wall.
        if let Some(b) = bump.filter(|b| b.fraction > 0.0 && b.normal.y > 0.2) {
            met.push((weight, dx, dz, b.at.y - ball));
        }
    }
    let total: f32 = met.iter().map(|m| m.0).sum();
    if total <= 0.0 {
        return None;
    }
    let mean =
        |of: fn(&(f32, f32, f32, f32)) -> f32| met.iter().map(|m| m.0 * of(m)).sum::<f32>() / total;
    let (mx, mz, my) = (mean(|m| m.1), mean(|m| m.2), mean(|m| m.3));
    // The plane that lies closest to all of it.
    let (mut xx, mut xz, mut zz, mut xy, mut zy) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (w, x, z, y) in &met {
        let (x, z, y) = (x - mx, z - mz, y - my);
        xx += w * x * x;
        xz += w * x * z;
        zz += w * z * z;
        xy += w * x * y;
        zy += w * z * y;
    }
    let area = xx * zz - xz * xz;
    let (mut a, mut b) = (0.0, 0.0);
    if area > 1e-5 * (total * radius * radius).powi(2) {
        (a, b) = ((xy * zz - zy * xz) / area, (zy * xx - xy * xz) / area);
    }
    let off = met
        .iter()
        .map(|(w, x, z, y)| w * (y - my - a * (x - mx) - b * (z - mz)).powi(2))
        .sum::<f32>();
    // What no plane fits is a step, on which a foot stays level.
    let plain = (1.0 - (off / total).sqrt() / (radius * 0.2)).clamp(0.0, 1.0);
    let steep = (a * a + b * b).sqrt();
    let less = plain * if steep > STEEP { STEEP / steep } else { 1.0 };
    let (a, b) = (a * less, b * less);
    Some(Ground {
        height: my - a * mx - b * mz,
        slope: (a, b),
        share: total / asked,
    })
}

/// From `0` to `1` as `v` goes from `from` to `to`, with no corners.
fn smooth(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A foot that stands on the ground.
struct Foot {
    bone: usize,
    /// Where the animation has it, in the scene.
    at: Vec3,
    /// How high over its floor the model has it at rest.
    ankle: f32,
    share: f32,
    under: Option<Ground>,
}

impl Posed<'_> {
    fn spot(&self, bone: usize) -> Option<Vec3> {
        let own = self.worlds.get(bone)?.transform_point(Vec3::ZERO);
        Some(self.out.transform_point(own))
    }

    /// The node a property of `h` leads to, seen from the model.
    fn target(&self, h: Handle<Node>, key: &str) -> Option<Mat4> {
        let node = self.tree.find(h, string_of(self.tree, h, key)?)?;
        // Not the model itself, nor what moves it.
        if node == h || node == self.h {
            return None;
        }
        let world = place((self.tree, self.models, self.land), node, Some(self));
        Some(self.back * world)
    }

    /// Stands the feet on the ground under them. The model stands with its lowest foot, and the
    /// others bend their knees; in the air they are left alone.
    fn stand(&mut self, feet: &[(Handle<Node>, usize, f32)]) {
        let still = self.land.still(self.tree, self.models);
        if still.is_empty() {
            return;
        }
        let base = self.out.transform_point(Vec3::ZERO);
        let rest = self.rig.rest_worlds();
        let size = self.out.transform_vector(Vec3::Y).length();
        let mut wide = 0.0_f32;
        let mut far = 0.0_f32;
        let mut all = Vec::new();
        for &(h, bone, share) in feet {
            let (Some(at), Some(long)) =
                (self.spot(bone), self.rig.limb_length(&self.worlds, bone))
            else {
                continue;
            };
            let radius = long * size * FOOT;
            let reach = float(self.tree, h, "ground_reach").unwrap_or(0.5);
            (wide, far) = (wide.max(radius), far.max(reach));
            let ankle = rest.get(bone).map_or(0.0, |w| {
                let at = self.out.transform_point(w.transform_point(Vec3::ZERO));
                (at.y - base.y).max(0.0)
            });
            all.push(Foot {
                bone,
                at,
                ankle,
                share,
                under: ground(still, Vec3::new(at.x, base.y, at.z), radius, reach),
            });
        }
        let middle = ground(still, base, wide, far);
        let found = all.iter().filter_map(|f| f.under).chain(middle);
        let highest = found.map(|g| g.height).fold(f32::NEG_INFINITY, f32::max);
        if !highest.is_finite() {
            return;
        }
        let stands = 1.0 - smooth(0.1 * far, 0.5 * far, base.y - highest);
        let goals: Vec<(usize, Vec3, f32, Quat)> = all
            .iter()
            .map(|f| {
                let Some(g) = f.under else {
                    return (f.bone, f.at, 0.0, Quat::IDENTITY);
                };
                let share = f.share * stands * smooth(0.2, 0.8, g.share);
                let (a, b) = (g.slope.0 * share, g.slope.1 * share);
                let up = Vec3::new(-a, 1.0, -b);
                // A foot that leans has its ankle further from the ground, straight up.
                let more = f.ankle * (up.length() - 1.0);
                let turn = Vec3::Y.cross(up);
                let turn = Quat::from_axis_angle(turn, turn.length().atan2(1.0));
                let off = (g.height - base.y) * share + more;
                (f.bone, f.at, off, turn.unwrap_or(Quat::IDENTITY))
            })
            .collect();
        let lowest = goals.iter().map(|g| g.2).fold(f32::INFINITY, f32::min);
        if !lowest.is_finite() {
            return;
        }
        let down = Mat4::from_translation(self.back.transform_vector(Vec3::Y * lowest));
        for world in &mut self.worlds {
            *world = down * *world;
        }
        let [x, y, ..] = self.out.axes();
        let own = Quat::from_axes(x, y).unwrap_or(Quat::IDENTITY);
        for (bone, at, off, turn) in goals {
            let reach = Reach {
                to: self.back.transform_point(at + Vec3::Y * off),
                pole: None,
                front: self.front,
                end: End::Kept(own.conjugate() * turn * own),
                amount: 1.0,
            };
            self.rig.reach(&mut self.worlds, bone, &reach);
        }
    }

    /// Does what one node says, unless it is a foot on the ground.
    fn obey(&mut self, h: Handle<Node>, bone: usize, share: f32) -> Option<()> {
        let to = self.target(h, "target_node")?;
        let at = to.transform_point(Vec3::ZERO);
        if self.tree.node(h)?.kind() == LOOK {
            let aim = Aim {
                at,
                front: self.front,
                limit: float(self.tree, h, "look_limit").unwrap_or(70.0_f32.to_radians()),
                bones: match self.tree.property(h, "look_bones") {
                    Some(Variant::Int(n)) => usize::try_from(*n).unwrap_or(1),
                    _ => 2,
                },
                amount: share,
            };
            self.rig.aim(&mut self.worlds, bone, &aim);
            return Some(());
        }
        let pole = self.target(h, "pole_node");
        let [x, y, ..] = to.axes();
        let end = match Quat::from_axes(x, y) {
            Some(turn) if on(self.tree, h, "target_turns", false) => End::Turned(turn),
            _ => End::Carried,
        };
        let reach = Reach {
            to: at,
            pole: pole.map(|p| p.transform_point(Vec3::ZERO)),
            front: self.front,
            end,
            amount: share,
        };
        self.rig.reach(&mut self.worlds, bone, &reach);
        Some(())
    }
}

/// Whether the node takes a foot to the ground.
pub(crate) fn stands(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.node(h).is_some_and(|n| n.kind() == LIMB)
        && string_of(tree, h, "target_kind") == Some("ground")
}

/// The pose the nodes under `h` make of `worlds`, which its animations gave; nothing without such
/// nodes. The feet come first and the others follow in the order of the scene.
pub(crate) fn pose(
    tree: &SceneTree,
    h: Handle<Node>,
    (model, models): (&Model3d, &Models),
    land: &Land,
    worlds: impl FnOnce() -> Vec<Mat4>,
) -> Option<Vec<Mat4>> {
    let all = movers(tree, h, &model.rig);
    if all.is_empty() {
        return None;
    }
    // Two models that hold each other are not followed round and round.
    let _within = land.enter()?;
    let out = place((tree, models, land), h, None);
    let mut posed = Posed {
        tree,
        models,
        land,
        h,
        rig: &model.rig,
        worlds: worlds(),
        front: model.rig.front(),
        out,
        back: out.inverse()?,
    };
    let (feet, rest): (Vec<_>, Vec<_>) = all.into_iter().partition(|m| stands(tree, m.0));
    if !feet.is_empty() {
        posed.stand(&feet);
    }
    let kind = |h| tree.node(h).map(Node::kind);
    let (swings, rest): (Vec<_>, Vec<_>) = rest.into_iter().partition(|m| kind(m.0) == Some(SWING));
    for (h, bone, share) in rest {
        posed.obey(h, bone, share);
    }
    let body = Body {
        tree,
        rig: &model.rig,
        out: posed.out,
        back: posed.back,
    };
    for swing in swings {
        body.swing(&models.swings, &mut posed.worlds, swing);
    }
    Some(posed.worlds)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::build_scene3d_with;

    /// Hips at 1, two legs of two bones with their feet at 0.1, a head at 1.6 and an arm.
    const BODY: &str = r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[
      {"name":"hips","mesh":0,"translation":[0,1,0],"children":[1,4,7,8,11]},
      {"name":"thigh.L","translation":[0.2,0,0],"children":[2]},
      {"name":"shin.L","translation":[0,-0.45,0.02],"children":[3]},
      {"name":"foot.L","translation":[0,-0.45,-0.02]},
      {"name":"thigh.R","translation":[-0.2,0,0],"children":[5]},
      {"name":"shin.R","translation":[0,-0.45,0.02],"children":[6]},
      {"name":"foot.R","translation":[0,-0.45,-0.02]},
      {"name":"head","translation":[0,0.6,0]},
      {"name":"arm","translation":[0.2,0.4,0],"children":[9]},
      {"name":"forearm","translation":[0.3,0,0],"children":[10]},
      {"name":"hand","translation":[0.3,0,0]},
      {"name":"tail","translation":[0,0,-0.1],"children":[12]},
      {"name":"tail.1","translation":[0,-0.2,0],"children":[13]},
      {"name":"tail.2","translation":[0,-0.2,0]}],
      "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
      "buffers":[{"byteLength":36,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAA"}],
      "bufferViews":[{"buffer":0,"byteLength":36}],
      "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},
        {"bufferView":0,"componentType":5126,"count":1,"type":"SCALAR"},
        {"bufferView":0,"componentType":5126,"count":1,"type":"VEC3"}],
      "animations":[{"name":"still","samplers":[{"input":1,"output":2}],
        "channels":[{"sampler":0,"target":{"node":10,"path":"translation"}}]}]}"#;

    pub(crate) fn set(t: &mut SceneTree, h: Handle<Node>, all: &[(&str, Variant)]) {
        for (key, value) in all {
            t.set_property(h, key, value.clone()).unwrap();
        }
    }

    pub(crate) fn vec(x: f32, y: f32, z: f32) -> Variant {
        Variant::Vec3(Vec3::new(x, y, z))
    }

    /// The body on a floor whose top is at 0, with a cube held by each bone asked for.
    pub(crate) struct Set {
        pub tree: SceneTree,
        pub models: Models,
        pub body: Handle<Node>,
    }

    impl Set {
        pub fn new() -> Set {
            let mut tree = SceneTree::new("Root", "Node3D").unwrap();
            let root = tree.root();
            let body = tree.add_child(root, "Body", "MeshInstance3D").unwrap();
            set(&mut tree, body, &[("mesh", "a.gltf".into())]);
            let mut models = Models::default();
            let model = Model3d::read(BODY.as_bytes(), &mut |_| Err(String::new())).unwrap();
            models.insert("a.gltf", model);
            let mut out = Set { tree, models, body };
            out.block("Floor", [0.0, -0.5, 0.0], [20.0, 1.0, 20.0]);
            out
        }

        fn block(&mut self, name: &str, at: [f32; 3], size: [f32; 3]) -> Handle<Node> {
            let root = self.tree.root();
            let h = self.tree.add_child(root, name, "StaticBody3D").unwrap();
            let [x, y, z] = at;
            let [w, u, d] = size;
            let all = [("position", vec(x, y, z)), ("size", vec(w, u, d))];
            set(&mut self.tree, h, &all);
            h
        }

        pub fn under(&mut self, name: &str, kind: &str, all: &[(&str, Variant)]) -> Handle<Node> {
            let h = self.tree.add_child(self.body, name, kind).unwrap();
            set(&mut self.tree, h, all);
            h
        }

        fn feet(&mut self) {
            for (name, bone) in [("Left", "foot.L"), ("Right", "foot.R")] {
                let all = [("bone_name", bone.into()), ("target_kind", "ground".into())];
                self.under(name, LIMB, &all);
            }
        }

        pub fn bone(&mut self, name: &str) -> Mat4 {
            let held = self.under("Probe", "BoneAttachment3D", &[("bone_name", name.into())]);
            let thing = self.tree.add_child(held, "Thing", "MeshInstance3D");
            let thing = thing.unwrap();
            set(&mut self.tree, thing, &[("mesh", "cube".into())]);
            let s = build_scene3d_with(&self.tree, &self.models);
            let found = s.objects.iter().find(|o| o.source == Some(thing));
            let world = found.unwrap().world;
            self.tree.remove(held).unwrap();
            world
        }

        pub fn at(&mut self, name: &str) -> Vec3 {
            self.bone(name).transform_point(Vec3::ZERO)
        }
    }

    fn near(a: Vec3, x: f32, y: f32, z: f32) {
        assert!(
            (a - Vec3::new(x, y, z)).length() < 5e-3,
            "{a:?} {x} {y} {z}"
        );
    }

    #[test]
    fn a_foot_on_a_step_bends_its_knee_and_one_over_a_hole_lowers_the_body() {
        let mut s = Set::new();
        s.feet();
        // On flat ground nothing moves.
        near(s.at("foot.L"), 0.2, 0.1, 0.0);
        near(s.at("hips"), 0.0, 1.0, 0.0);
        s.block("Step", [0.5, 0.1, 0.0], [0.8, 0.2, 2.0]);
        near(s.at("foot.L"), 0.2, 0.3, 0.0);
        near(s.at("foot.R"), -0.2, 0.1, 0.0);
        near(s.at("hips"), 0.0, 1.0, 0.0);
        assert!(s.at("shin.L").z > 0.2);
        // Standing on the step, the other foot goes down and the body with it.
        set(&mut s.tree, s.body, &[("position", vec(0.0, 0.2, 0.0))]);
        near(s.at("foot.L"), 0.2, 0.3, 0.0);
        near(s.at("foot.R"), -0.2, 0.1, 0.0);
        near(s.at("hips"), 0.0, 1.0, 0.0);
        near(s.at("head"), 0.0, 1.6, 0.0);
        // In the air the feet hang as the animation has them.
        set(&mut s.tree, s.body, &[("position", vec(0.0, 0.6, 0.0))]);
        near(s.at("foot.R"), -0.2, 0.7, 0.0);
        near(s.at("hips"), 0.0, 1.6, 0.0);
    }

    #[test]
    fn a_foot_goes_over_the_edge_of_a_step_without_a_jump() {
        let mut s = Set::new();
        s.feet();
        s.block("Step", [0.0, 0.1, 5.0], [4.0, 0.2, 10.0]);
        let mut last: Option<f32> = None;
        let mut heights = (f32::MAX, f32::MIN);
        for i in 0..80 {
            let z = -0.12 + i as f32 * 0.003;
            set(&mut s.tree, s.body, &[("position", vec(0.0, 0.0, z))]);
            let y = s.at("foot.L").y;
            if let Some(last) = last {
                assert!((y - last).abs() < 0.02, "{last} to {y} at {z}");
            }
            heights = (heights.0.min(y), heights.1.max(y));
            last = Some(y);
        }
        assert!((heights.0 - 0.1).abs() < 5e-3 && (heights.1 - 0.3).abs() < 5e-3);
    }

    #[test]
    fn a_foot_lies_flat_on_a_slope() {
        let mut s = Set::new();
        s.feet();
        let slope = s.block("Slope", [0.0, 0.0, 0.0], [20.0, 0.2, 20.0]);
        let turn = 0.3_f32;
        set(&mut s.tree, slope, &[("rotation", vec(-turn, 0.0, 0.0))]);
        let [_, up, ..] = s.bone("foot.L").axes();
        assert!((up.z.atan2(up.y) + turn).abs() < 0.02, "{up:?}");
        // The sole touches it: the ankle is as far from the slope as it was from the floor.
        let foot = s.at("foot.L");
        let off = foot.y * turn.cos() - foot.z * turn.sin();
        assert!((off - 0.2).abs() < 0.01, "{off}");
    }

    #[test]
    fn a_hand_reaches_a_node_and_the_head_looks_at_it() {
        let mut s = Set::new();
        let root = s.tree.root();
        let cup = s.tree.add_child(root, "Cup", "Node3D").unwrap();
        set(&mut s.tree, cup, &[("position", vec(0.4, 1.5, 0.4))]);
        let own = [
            ("bone_name", "hand".into()),
            ("target_node", "../../Cup".into()),
        ];
        let hand = s.under("Reach", LIMB, &own);
        near(s.at("hand"), 0.4, 1.5, 0.4);
        // It follows the model: the place is of the scene.
        set(&mut s.tree, s.body, &[("position", vec(0.2, 0.0, 0.1))]);
        near(s.at("hand"), 0.4, 1.5, 0.4);
        set(&mut s.tree, hand, &[("influence", Variant::Float(0.0))]);
        near(s.at("hand"), 1.0, 1.4, 0.1);
        let own = [
            ("bone_name", "head".into()),
            ("target_node", "../../Cup".into()),
            ("look_bones", Variant::Int(1)),
        ];
        s.under("Look", LOOK, &own);
        let [_, _, ahead, _] = s.bone("head").axes();
        let to = Vec3::new(0.2, -0.1, 0.3).normalized().unwrap();
        assert!(ahead.dot(to) > 0.9999, "{ahead:?}");
    }

    #[test]
    fn a_hand_holds_what_another_bone_carries_and_two_models_do_not_hang() {
        let mut s = Set::new();
        let held = s.under("Held", "BoneAttachment3D", &[("bone_name", "head".into())]);
        let hat = s.tree.add_child(held, "Hat", "Node3D").unwrap();
        set(&mut s.tree, hat, &[("position", vec(0.2, 0.0, 0.0))]);
        let own = [
            ("bone_name", "hand".into()),
            ("target_node", "../Held/Hat".into()),
        ];
        s.under("Reach", LIMB, &own);
        near(s.at("hand"), 0.2, 1.6, 0.0);
        s.tree.remove(held).unwrap();
        // Each reaches for the hand of the other.
        let root = s.tree.root();
        let other = s.tree.add_child(root, "Other", "MeshInstance3D").unwrap();
        let first = s.body;
        let all = [("mesh", "a.gltf".into()), ("position", vec(1.0, 0.0, 0.5))];
        set(&mut s.tree, other, &all);
        for (body, name) in [(first, "Other"), (other, "Body")] {
            s.body = body;
            s.under("Palm", "BoneAttachment3D", &[("bone_name", "hand".into())]);
            let to = format!("../../{name}/Palm");
            let own = [
                ("bone_name", "hand".into()),
                ("target_node", to.as_str().into()),
            ];
            s.under("Take", LIMB, &own);
        }
        assert!(s.at("hand").is_finite());
    }
}
