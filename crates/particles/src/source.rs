// SPDX-License-Identifier: MIT
//! Shapes particles are born all over: lists of points, and the surface of a model, a picture or
//! a polygon, which who draws them cuts into patches.

use orbe_core::{Handle, Variant};
use orbe_math::{Color, Vec3};
use orbe_scene::{Node, SceneTree};

/// Most patches a source keeps.
pub const MAX_PATCHES: usize = 100_000;

const WHITE: Color = Color {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 1.0,
};

/// A bit of a surface: a point, a triangle or a parallelogram.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    /// A corner of it.
    pub at: Vec3,
    /// From that corner to the next ones; both zero for a point.
    pub sides: (Vec3, Vec3),
    /// Whether it is a parallelogram and not a triangle.
    pub whole: bool,
    /// The way out of it; zero when it has none.
    pub out: Vec3,
    /// Its colour.
    pub color: Color,
}

impl Patch {
    /// A single point.
    pub fn point(at: Vec3) -> Patch {
        Patch {
            at,
            sides: (Vec3::ZERO, Vec3::ZERO),
            whole: false,
            out: Vec3::ZERO,
            color: WHITE,
        }
    }

    /// A triangle.
    pub fn triangle([a, b, c]: [Vec3; 3]) -> Patch {
        Patch {
            sides: (b - a, c - a),
            ..Patch::point(a)
        }
    }

    fn area(&self) -> f32 {
        let (a, b) = self.sides;
        a.cross(b).length() * if self.whole { 1.0 } else { 0.5 }
    }

    fn middle(&self) -> Vec3 {
        let (a, b) = self.sides;
        self.at + (a + b) * if self.whole { 0.5 } else { 1.0 / 3.0 }
    }
}

/// Where one particle is born.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spot {
    pub(crate) at: Vec3,
    /// The way out of what it is born from.
    pub(crate) out: Option<Vec3>,
    pub(crate) color: Color,
}

impl Spot {
    pub(crate) fn plain(at: Vec3) -> Spot {
        Spot {
            at,
            out: None,
            color: WHITE,
        }
    }
}

/// A shape particles are born all over, evenly.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Source {
    patches: Vec<Patch>,
    /// The area of each patch and all before it.
    sums: Vec<f64>,
    middle: Vec3,
}

impl Source {
    /// The shape these patches make: the larger one is, the more are born on it, and as many on
    /// each when they are all points. None when nothing is left of them.
    pub fn new(patches: impl IntoIterator<Item = Patch>) -> Option<Source> {
        let sound = |p: &Patch| {
            let (a, b) = p.sides;
            [p.at, a, b, p.out].iter().all(|v| v.is_finite()) && p.area().is_finite()
        };
        let patches: Vec<Patch> = patches
            .into_iter()
            .filter(sound)
            .take(MAX_PATCHES)
            .collect();
        let bare = patches.iter().all(|p| p.area() <= 0.0);
        let mut sum = 0.0;
        let mut middle = Vec3::ZERO;
        let share = 1.0 / patches.len().max(1) as f32;
        let sums = patches
            .iter()
            .map(|p| {
                sum += if bare { 1.0 } else { f64::from(p.area()) };
                middle = middle + p.middle() * share;
                sum
            })
            .collect();
        (!patches.is_empty()).then_some(Source {
            patches,
            sums,
            middle,
        })
    }

    /// The spot the numbers `u`, from 0 to 1, pick.
    pub(crate) fn spot(&self, [which, a, b]: [f32; 3]) -> Option<Spot> {
        let far = self.sums.last()? * f64::from(which);
        let i = self.sums.partition_point(|s| *s <= far);
        let p = self.patches.get(i).or(self.patches.last())?;
        // The half of the parallelogram past the triangle folds back onto it.
        let (a, b) = if !p.whole && a + b > 1.0 {
            (1.0 - a, 1.0 - b)
        } else {
            (a, b)
        };
        let at = p.at + p.sides.0 * a + p.sides.1 * b;
        // What has no way out of its own goes away from the middle of it all.
        let out = p.out.normalized().or((at - self.middle).normalized());
        Some(Spot {
            at,
            out,
            color: p.color,
        })
    }
}

fn number(v: &Variant) -> Option<f32> {
    match v {
        Variant::Float(f) => Some(*f as f32),
        Variant::Int(i) => Some(*i as f32),
        _ => None,
    }
}

/// The list `key` holds, as `N` numbers an item, whether it is written as items or as bare numbers.
fn list<const N: usize>(
    tree: &SceneTree,
    h: Handle<Node>,
    key: &str,
    item: impl Fn(&Variant) -> Option<[f32; N]>,
) -> Vec<[f32; N]> {
    let Some(Variant::Array(all)) = tree.property(h, key) else {
        return Vec::new();
    };
    if all.first().is_some_and(|v| number(v).is_some()) {
        let chunk = |c: &[Variant; N]| {
            let mut out = [0.0; N];
            for (to, from) in out.iter_mut().zip(c) {
                *to = number(from)?;
            }
            Some(out)
        };
        let whole = all.as_chunks().0.iter().take(MAX_PATCHES);
        return whole.map_while(chunk).collect();
    }
    all.iter().take(MAX_PATCHES).map_while(item).collect()
}

/// The points in the `emission_points` of an emitter, with their `emission_normals` and
/// `emission_colors`.
pub(crate) fn points(tree: &SceneTree, h: Handle<Node>, flat: bool) -> Option<Source> {
    let vectors = |key: &str| -> Vec<Vec3> {
        if flat {
            let flat = |v: &Variant| match v {
                Variant::Vec2(v) => Some([v.x, v.y]),
                _ => None,
            };
            let all = list(tree, h, key, flat).into_iter();
            return all.map(|[x, y]| Vec3::new(x, y, 0.0)).collect();
        }
        let solid = |v: &Variant| match v {
            Variant::Vec3(v) => Some([v.x, v.y, v.z]),
            _ => None,
        };
        let all = list(tree, h, key, solid).into_iter();
        all.map(|[x, y, z]| Vec3::new(x, y, z)).collect()
    };
    let colors = list(tree, h, "emission_colors", |v| match v {
        Variant::Color(c) => Some([c.r, c.g, c.b, c.a]),
        _ => None,
    });
    let normals = vectors("emission_normals");
    let patch = |(i, at): (usize, Vec3)| Patch {
        out: normals.get(i).copied().unwrap_or(Vec3::ZERO),
        color: colors
            .get(i)
            .map_or(WHITE, |[r, g, b, a]| Color::new(*r, *g, *b, *a)),
        ..Patch::point(at)
    };
    Source::new(
        vectors("emission_points")
            .into_iter()
            .enumerate()
            .map(patch),
    )
}
