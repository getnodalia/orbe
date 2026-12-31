// SPDX-License-Identifier: MIT
//! Emitters born from the particles of another: `born_from` names that emitter, and each of its
//! particles lets go `amount` of this one's, all at once where it dies or one after another along
//! its way (`born_when`). A rocket that bursts, a drop that splashes and an ember that smokes are
//! made like this, and the burst of one can burst again.

use orbe_core::{Handle, Variant};
use orbe_math::{Color, Mat4, Vec3};
use orbe_scene::{Node, SceneTree};

use crate::emitter::Emitter;
use crate::{clock, flag, num, Surroundings, MAX_PARTICLES};

/// Most emitters in a row that are born from one another.
const MAX_LINKS: usize = 4;
/// The property where an emitter keeps how long what is born from its particles goes on after them.
const HEIRS: &str = "emitter_heirs";

/// One particle's birth, which everything about it follows from.
#[derive(Clone, Debug)]
pub(crate) struct Birth {
    /// When, in the time of the first emitter of the chain.
    pub(crate) born: f64,
    pub(crate) life: f64,
    /// Where its emitter was, or where the particle it comes from was.
    pub(crate) place: Mat4,
    /// The velocity it keeps from the particle it comes from.
    pub(crate) carried: Vec3,
    /// What its random numbers are drawn from.
    pub(crate) who: (u64, u64),
    pub(crate) tint: Color,
}

/// The emitter whose particles `h` is born from; `None` when it is let go by itself.
fn source(tree: &SceneTree, h: Handle<Node>) -> Option<Option<Handle<Node>>> {
    match tree.property(h, "born_from") {
        Some(Variant::Str(path)) if !path.is_empty() => Some(tree.find(h, path)),
        _ => None,
    }
}

/// The births of the emitter `h`, which reads as `e`, among which are all of those no longer than
/// `span` seconds ago, and the time it is.
pub(crate) fn births(
    tree: &SceneTree,
    h: Handle<Node>,
    e: &Emitter,
    world: &dyn Fn(Handle<Node>) -> Mat4,
    around: &Surroundings,
    (span, links): (f64, usize),
) -> Option<(f64, Vec<Birth>)> {
    let Some(source) = source(tree, h) else {
        let (time, stop) = clock(tree, h);
        // An emitter that never ran (as in the editor) shows one full cycle, so its shape can be
        // seen.
        let ran = matches!(tree.property(h, "emitter_time"), Some(Variant::Float(_)));
        let time = if ran { time } else { e.lifetime() * 0.999 };
        return Some((time, e.births(time, stop, &world(h), span)));
    };
    if links >= MAX_LINKS {
        return None;
    }
    let from = source?;
    let parent = Emitter::read(tree, from)?;
    let reach = (span + parent.lifetime(), links + 1);
    let (time, parents) = births(tree, from, &parent, world, around, reach)?;
    let let_go = LetGo {
        along: num(tree, h, "born_when", 0.0) as i64 == 1,
        keeps: num(tree, h, "born_speed_kept", 0.0).clamp(-10.0, 10.0) as f32,
        tinted: flag(tree, h, "born_tinted", false),
        world: world(h),
        span,
    };
    let mut out = Vec::new();
    for p in &parents {
        if out.len() >= MAX_PARTICLES {
            break;
        }
        let_go.from(p, &parent, e, time, around, &mut out);
    }
    out.truncate(MAX_PARTICLES);
    Some((time, out))
}

/// How an emitter is born from the particles of another.
struct LetGo {
    along: bool,
    keeps: f32,
    tinted: bool,
    world: Mat4,
    span: f64,
}

impl LetGo {
    /// Adds what the particle `p` of `parent` has let go of `e` until `time`.
    fn from(
        &self,
        p: &Birth,
        parent: &Emitter,
        e: &Emitter,
        time: f64,
        around: &Surroundings,
        out: &mut Vec<Birth>,
    ) {
        let age = time - p.born;
        let n = e.amount();
        let born = if self.along {
            let each = p.life / n.max(1) as f64;
            let mut ages: Vec<f64> = (0..n).map(|j| (j as f64 + 0.5) * each).collect();
            ages.retain(|a| *a <= age && *a >= age - self.span);
            parent.passes(p, &ages, around)
        } else if age - p.life > self.span {
            Vec::new()
        } else {
            let end = parent.end(p, age.min(p.life), around);
            end.map_or_else(Vec::new, |end| vec![end; n])
        };
        let tint = if self.tinted {
            parent.colour_at_birth(p, around)
        } else {
            Color::new(1.0, 1.0, 1.0, 1.0)
        };
        out.extend(
            born.into_iter()
                .zip(0_u64..)
                .map(|((at, place, speed), j)| {
                    let who = (
                        (p.who.0.wrapping_add(1))
                            .wrapping_mul(0x1_0001)
                            .wrapping_add(j),
                        p.who.1,
                    );
                    let mut there = self.world;
                    there.cols[3] = [place.x, place.y, place.z, 1.0];
                    Birth {
                        born: p.born + at,
                        life: e.life_of(who),
                        place: there,
                        carried: speed * self.keeps,
                        who,
                        tint,
                    }
                }),
        );
    }
}

/// How long, in seconds, what is born from the particles of `h` goes on after them.
pub fn afterlife(tree: &SceneTree, h: Handle<Node>) -> f64 {
    num(tree, h, HEIRS, 0.0).clamp(0.0, 1.0e6)
}

/// Lets the emitter `h` is born from know how long the particles of `h` go on after its own.
pub(crate) fn note(tree: &mut SceneTree, h: Handle<Node>, lifetime: f64) {
    let Some(from) = source(tree, h).flatten().filter(|from| *from != h) else {
        return;
    };
    // Two that name each other would add to it for ever.
    let after = (lifetime + afterlife(tree, h)).min(lifetime * MAX_LINKS as f64);
    if after > afterlife(tree, from) {
        let _ = tree.set_property(from, HEIRS, Variant::Float(after));
    }
}
