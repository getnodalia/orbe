// SPDX-License-Identifier: MIT
//! What stands around emitters: for flat ones the ground they are given, and for 3D ones the solids their particles bounce on
//! (`GPUParticlesCollisionBox3D`, `GPUParticlesCollisionSphere3D`) and what pulls them
//! (`GPUParticlesAttractorBox3D`, `GPUParticlesAttractorSphere3D`).

use std::sync::Arc;

use orbe_core::{Handle, Variant};
use orbe_math::{Mat4, Vec3};
use orbe_physics::Still;
use orbe_scene::{Node, SceneTree};

use crate::source::Source;
use crate::{is_2d, is_3d, num, vec3};

/// Most solids and most pulls that are read from a scene.
const MAX_AROUND: usize = 32;

/// A box or a ball, placed in the scene.
#[derive(Clone, Debug, PartialEq)]
struct Body {
    centre: Vec3,
    /// Its directions, one unit long.
    axes: [Vec3; 3],
    /// Half its size along each, or its radius along all of them.
    half: Vec3,
    round: bool,
}

impl Body {
    fn read(tree: &SceneTree, h: Handle<Node>, world: &Mat4, round: bool) -> Option<Body> {
        let [x, y, z, centre] = world.axes();
        let half = if round {
            let r = num(tree, h, "radius", 1.0).max(0.0) as f32;
            Vec3::new(r, r, r)
        } else {
            vec3(tree, h, "size", Vec3::new(2.0, 2.0, 2.0)) * 0.5
        };
        let body = Body {
            centre,
            axes: [x.normalized()?, y.normalized()?, z.normalized()?],
            half: Vec3::new(
                half.x.abs() * x.length(),
                half.y.abs() * y.length(),
                half.z.abs() * z.length(),
            ),
            round,
        };
        (body.half.is_finite() && centre.is_finite()).then_some(body)
    }

    /// `p` along the body's directions, from its middle.
    fn inside(&self, p: Vec3) -> Vec3 {
        let d = p - self.centre;
        let [x, y, z] = self.axes;
        Vec3::new(d.dot(x), d.dot(y), d.dot(z))
    }
}

/// Something particles bounce on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Solid(Body);

impl Solid {
    /// How deep a ball of `radius` at `p` is in it, and which way is out.
    pub(crate) fn touch(&self, p: Vec3, radius: f32) -> Option<(f32, Vec3)> {
        let Body { axes, half, .. } = &self.0;
        let q = self.0.inside(p);
        if self.0.round {
            let far = q.length();
            let depth = half.x + radius - far;
            let out = (p - self.0.centre).normalized().unwrap_or(Vec3::Y);
            return (depth > 0.0).then_some((depth, out));
        }
        let near = Vec3::new(
            q.x.clamp(-half.x, half.x),
            q.y.clamp(-half.y, half.y),
            q.z.clamp(-half.z, half.z),
        );
        let [x, y, z] = *axes;
        let gap = q - near;
        if let Some(way) = gap.normalized() {
            let depth = radius - gap.length();
            return (depth > 0.0).then(|| (depth, x * way.x + y * way.y + z * way.z));
        }
        // Inside: out through the nearest side.
        let sides = [
            (half.x - q.x.abs(), x * 1.0_f32.copysign(q.x)),
            (half.y - q.y.abs(), y * 1.0_f32.copysign(q.y)),
            (half.z - q.z.abs(), z * 1.0_f32.copysign(q.z)),
        ];
        let (depth, out) = sides.into_iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
        Some((depth + radius, out))
    }
}

/// Something that pulls particles, or pushes them when its strength is negative.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pull {
    body: Body,
    strength: f32,
    attenuation: f32,
    directionality: f32,
}

impl Pull {
    /// The acceleration it gives a particle at `p`.
    pub(crate) fn at(&self, p: Vec3) -> Vec3 {
        let (q, half) = (self.body.inside(p), self.body.half);
        let part = |v: f32, half: f32| if half > 0.0 { v / half } else { f32::INFINITY };
        let parts = Vec3::new(part(q.x, half.x), part(q.y, half.y), part(q.z, half.z));
        let far = if self.body.round {
            parts.length()
        } else {
            parts.x.abs().max(parts.y.abs()).max(parts.z.abs())
        };
        // Nor from one that is not a number.
        if far.is_nan() || far >= 1.0 {
            return Vec3::ZERO;
        }
        let inwards = (self.body.centre - p).normalized().unwrap_or(Vec3::ZERO);
        let ahead = -self.body.axes[2];
        let way = inwards.lerp(ahead, self.directionality);
        way * ((1.0 - far).powf(self.attenuation) * self.strength)
    }
}

/// The solids and pulls of a scene, and the shapes its particles are born all over.
#[derive(Clone, Debug, Default)]
pub struct Surroundings {
    pub(crate) solids: Vec<Solid>,
    pub(crate) pulls: Vec<Pull>,
    /// What flat particles bounce on.
    pub(crate) ground: Option<Still>,
    /// For each emitter that is born from a shape, that shape and what takes it to the emitter's
    /// own space.
    sources: Vec<(Handle<Node>, Arc<Source>, Mat4)>,
}

/// The node whose shape the emitter `h` is born all over (`emission_from`), when it is.
pub fn shaped_after(tree: &SceneTree, h: Handle<Node>) -> Option<Handle<Node>> {
    let kind = tree.node(h)?.kind();
    if !(is_2d(kind) || is_3d(kind)) || num(tree, h, "emission_shape", 0.0) as i64 != 7 {
        return None;
    }
    match tree.property(h, "emission_from") {
        Some(Variant::Str(path)) if !path.is_empty() => tree.find(h, path),
        _ => None,
    }
}

impl Surroundings {
    /// With `ground` for flat particles to bounce on.
    #[must_use]
    pub fn on(mut self, ground: Still) -> Surroundings {
        self.ground = (!ground.is_empty()).then_some(ground);
        self
    }

    /// Lets the emitters of `tree` be born all over the nodes they name: `shape` cuts one into its
    /// `Source`, in its own space, and `world` says where each node is.
    #[must_use]
    pub fn with_shapes(
        mut self,
        tree: &SceneTree,
        world: impl Fn(Handle<Node>) -> Mat4,
        shape: impl Fn(Handle<Node>) -> Option<Source>,
    ) -> Surroundings {
        let mut cut: Vec<(Handle<Node>, Option<Arc<Source>>)> = Vec::new();
        for h in tree.subtree(tree.root()) {
            let Some(from) = shaped_after(tree, h) else {
                continue;
            };
            let known = cut.iter().find(|(n, _)| *n == from).map(|(_, s)| s.clone());
            let source = known.unwrap_or_else(|| {
                let made = shape(from).map(Arc::new);
                cut.push((from, made.clone()));
                made
            });
            let to = world(h).inverse().map(|back| back * world(from));
            if let (Some(source), Some(to)) = (source, to) {
                self.sources.push((h, source, to));
            }
        }
        self
    }

    /// The shape the emitter `h` is born all over, and what takes it to the emitter's space.
    pub(crate) fn source(&self, h: Handle<Node>) -> Option<(&Source, &Mat4)> {
        let (_, source, to) = self.sources.iter().find(|(n, ..)| *n == h)?;
        Some((source, to))
    }

    /// Those of `tree`, each where `world` says its node is.
    pub fn read(tree: &SceneTree, world: impl Fn(Handle<Node>) -> Mat4) -> Surroundings {
        let mut all = Surroundings::default();
        for h in tree.subtree(tree.root()) {
            let kind = tree.node(h).map_or("", Node::kind);
            match kind {
                "GPUParticlesCollisionBox3D" | "GPUParticlesCollisionSphere3D"
                    if all.solids.len() < MAX_AROUND =>
                {
                    let body = Body::read(tree, h, &world(h), kind.ends_with("Sphere3D"));
                    all.solids.extend(body.map(Solid));
                }
                "GPUParticlesAttractorBox3D" | "GPUParticlesAttractorSphere3D"
                    if all.pulls.len() < MAX_AROUND =>
                {
                    let body = Body::read(tree, h, &world(h), kind.ends_with("Sphere3D"));
                    all.pulls.extend(body.map(|body| Pull {
                        body,
                        strength: num(tree, h, "strength", 1.0) as f32,
                        attenuation: num(tree, h, "attenuation", 1.0).clamp(0.0, 100.0) as f32,
                        directionality: num(tree, h, "directionality", 0.0).clamp(0.0, 1.0) as f32,
                    }));
                }
                _ => {}
            }
        }
        all
    }
}
