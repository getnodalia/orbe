// SPDX-License-Identifier: MIT
//! What animations say the properties of a scene are at one moment, and mixing several of those.

use crate::Animation;
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Vec2, Vec3};
use orbe_scene::{Node, SceneTree};
use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};

/// The numbers of a value that can be mixed.
fn parts(v: &Variant) -> Option<[f64; 4]> {
    let f = f64::from;
    Some(match v {
        Variant::Float(x) => [*x, 0.0, 0.0, 0.0],
        Variant::Int(x) => [*x as f64, 0.0, 0.0, 0.0],
        Variant::Vec2(v) => [f(v.x), f(v.y), 0.0, 0.0],
        Variant::Vec3(v) => [f(v.x), f(v.y), f(v.z), 0.0],
        Variant::Color(c) => [f(c.r), f(c.g), f(c.b), f(c.a)],
        _ => return None,
    })
}

/// The numbers a value is made of, one for a number and four for a colour. `None` for a value that is
/// not made of numbers, or of ones that are not finite.
pub fn numbers(v: &Variant) -> Option<Vec<f64>> {
    let count = match v {
        Variant::Float(_) | Variant::Int(_) => 1,
        Variant::Vec2(_) => 2,
        Variant::Vec3(_) => 3,
        _ => 4,
    };
    let all = parts(v)?;
    all.iter()
        .all(|n| n.is_finite())
        .then(|| all.into_iter().take(count).collect())
}

/// `v` with its number `which` changed to `to`; as it is when it has no such number.
pub fn with_number(v: &Variant, which: usize, to: f64) -> Variant {
    let changed = || {
        let mut all = parts(v)?;
        *all.get_mut(which)? = to;
        whole(v, all)
    };
    changed().unwrap_or_else(|| v.clone())
}

/// The value of the kind of `like` made of `parts`.
fn whole(like: &Variant, [x, y, z, w]: [f64; 4]) -> Option<Variant> {
    let f = |v: f64| v as f32;
    Some(match like {
        Variant::Float(_) => Variant::Float(x),
        Variant::Int(_) => Variant::Int(x.round() as i64),
        Variant::Vec2(_) => Variant::Vec2(Vec2::new(f(x), f(y))),
        Variant::Vec3(_) => Variant::Vec3(Vec3::new(f(x), f(y), f(z))),
        Variant::Color(_) => Variant::Color(Color::new(f(x), f(y), f(z), f(w))),
        _ => return None,
    })
}

/// The sum of `values`, each times its share. `None` when they are not all of one kind that has a
/// sum; whole numbers and others together count as numbers.
pub(crate) fn sum(values: &[(&Variant, f64)]) -> Option<Variant> {
    let (first, _) = values.first()?;
    let mut like: &Variant = first;
    let mut total = [0.0; 4];
    for (v, share) in values {
        let mixed = matches!((like, v), (Variant::Int(_), Variant::Float(_)));
        let same = std::mem::discriminant(like) == std::mem::discriminant(*v);
        if mixed {
            like = v;
        } else if !same && !matches!((like, v), (Variant::Float(_), Variant::Int(_))) {
            return None;
        }
        for (t, p) in total.iter_mut().zip(parts(v)?) {
            *t += p * share;
        }
    }
    whole(like, total)
}

/// `v` with whole turns added to each of its angles so that they are the nearest to those of `to`.
fn nearest_turn(v: &Variant, to: &Variant) -> Variant {
    let turned = parts(v).zip(parts(to)).and_then(|(mut a, b)| {
        for (a, b) in a.iter_mut().zip(b) {
            *a = b + (*a - b + PI).rem_euclid(TAU) - PI;
        }
        whole(v, a)
    });
    turned.unwrap_or_else(|| v.clone())
}

/// The part `t` of the way from `a` to `b`. What cannot be mixed is `a` in the first half and `b`
/// in the second. Angles go the short way round.
fn between(property: &str, a: &Variant, b: &Variant, t: f64) -> Variant {
    let end = if property == "rotation" {
        nearest_turn(b, a)
    } else {
        b.clone()
    };
    let nearer = if t < 0.5 { a } else { b };
    sum(&[(a, 1.0 - t), (&end, t)]).unwrap_or_else(|| nearer.clone())
}

/// The values of some properties of some nodes, by the path of the node and the property's name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pose {
    values: BTreeMap<(String, String), Variant>,
}

impl Pose {
    /// What `animation` says at time `t`.
    pub fn of(animation: &Animation, t: f32) -> Pose {
        let t = animation.wrap(t);
        let tracks = animation.tracks().iter();
        let values = tracks.filter_map(|track| {
            let key = (track.node().to_string(), track.property().to_string());
            Some((key, track.sample(t)?))
        });
        Pose {
            values: values.collect(),
        }
    }

    /// The value of `property` of the node at `node`, if this pose has one.
    pub fn value(&self, node: &str, property: &str) -> Option<&Variant> {
        self.values.get(&(node.to_string(), property.to_string()))
    }

    /// The average of `poses`, each counted by its weight. A property is averaged over the poses
    /// that have it. Poses with no weight say nothing.
    pub fn average(poses: impl IntoIterator<Item = (Pose, f32)>) -> Pose {
        let mut total: BTreeMap<(String, String), (Variant, f64)> = BTreeMap::new();
        for (pose, weight) in poses {
            if !(weight.is_finite() && weight > 0.0) {
                continue;
            }
            let weight = f64::from(weight);
            for (key, value) in pose.values {
                match total.get_mut(&key) {
                    Some((so_far, sum)) => {
                        *sum += weight;
                        *so_far = between(&key.1, so_far, &value, weight / *sum);
                    }
                    None => {
                        total.insert(key, (value, weight));
                    }
                }
            }
        }
        Pose {
            values: total.into_iter().map(|(k, (v, _))| (k, v)).collect(),
        }
    }

    /// From this pose to `other`: this one at 0, `other` at 1.
    pub fn mix(self, other: Pose, amount: f32) -> Pose {
        let amount = if amount.is_finite() { amount } else { 0.0 };
        let amount = amount.clamp(0.0, 1.0);
        Pose::average([(self, 1.0 - amount), (other, amount)])
    }

    /// This pose with `amount` of how far `moved` is from `rest` added to it. What has no sum stays,
    /// and so does what only one of them has.
    pub fn add(mut self, moved: &Pose, rest: &Pose, amount: f32) -> Pose {
        let amount = f64::from(if amount.is_finite() { amount } else { 0.0 });
        for (key, value) in &mut self.values {
            if let (Some(to), Some(from)) = (moved.values.get(key), rest.values.get(key)) {
                if let Some(v) = sum(&[(value, 1.0), (to, amount), (from, -amount)]) {
                    *value = v;
                }
            }
        }
        self
    }

    /// This pose, with nothing (zero) for what `like` has and this one does not.
    pub fn or_nothing(mut self, like: &Pose) -> Pose {
        for (key, value) in &like.values {
            if !self.values.contains_key(key) {
                if let Some(zero) = sum(&[(value, 0.0)]) {
                    self.values.insert(key.clone(), zero);
                }
            }
        }
        self
    }

    /// Gives the nodes under `root` these values. Returns how many properties were set; what cannot
    /// be found is skipped.
    pub fn apply(self, tree: &mut SceneTree, root: Handle<Node>) -> usize {
        let mut applied = 0;
        for ((node, property), value) in self.values {
            if let Some(node) = tree.find(root, &node) {
                applied += usize::from(tree.set_property(node, &property, value).is_ok());
            }
        }
        applied
    }
}

/// How much each of `points` counts at `at`, in all 1: only the point itself at a point, and
/// between points those around it. Between two points on a line it is the plain linear mix.
/// Points that are not finite count nothing.
pub fn shares(points: &[Vec2], at: Vec2) -> Vec<f32> {
    let at = if at.is_finite() { at } else { Vec2::ZERO };
    let raw = points.iter().enumerate().map(|(i, p)| {
        if !p.is_finite() {
            return 0.0;
        }
        // Another point takes over the more, the further `at` is on the way to it.
        let others = points.iter().enumerate().filter(|(j, q)| {
            // Of several points at one place the first counts.
            q.is_finite() && *j != i && (*q != p || *j < i)
        });
        others.fold(1.0_f32, |least, (_, q)| {
            let way = *q - *p;
            let long = way.dot(way);
            let left = if long > 0.0 {
                1.0 - (at - *p).dot(way) / long
            } else {
                0.0
            };
            least.min(left).max(0.0)
        })
    });
    let raw: Vec<f32> = raw.collect();
    let total: f32 = raw.iter().sum();
    if total > 0.0 && total.is_finite() {
        raw.into_iter().map(|w| w / total).collect()
    } else {
        raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(values: &[(&str, Variant)]) -> Pose {
        let all = values.iter();
        Pose {
            values: all
                .map(|(k, v)| ((".".to_string(), k.to_string()), v.clone()))
                .collect(),
        }
    }

    fn number(p: &Pose, key: &str) -> f64 {
        match p.value(".", key) {
            Some(Variant::Float(f)) => *f,
            other => panic!("{key}: {other:?}"),
        }
    }

    #[test]
    fn an_average_counts_each_pose_by_its_weight() {
        let at = |x: f64| pose(&[("x", Variant::Float(x))]);
        let all = Pose::average([(at(0.0), 1.0), (at(10.0), 1.0), (at(40.0), 2.0)]);
        assert!((number(&all, "x") - 22.5).abs() < 1e-9);
        let none = Pose::average([(at(5.0), 0.0), (at(5.0), f32::NAN), (at(5.0), -1.0)]);
        assert_eq!(none, Pose::default());
        // What one pose does not say does not pull the other to zero.
        let half = at(8.0).mix(pose(&[("y", Variant::Float(2.0))]), 0.5);
        assert_eq!((number(&half, "x"), number(&half, "y")), (8.0, 2.0));
        assert_eq!(at(8.0).mix(at(9.0), 1.0), at(9.0));
        assert_eq!(at(8.0).mix(at(9.0), f32::NAN), at(8.0));
    }

    #[test]
    fn angles_go_the_short_way_and_words_change_halfway() {
        let turn = |a: f64| pose(&[("rotation", Variant::Float(a))]);
        let half = turn(3.0).mix(turn(-3.0), 0.5);
        assert!((number(&half, "rotation").abs() - PI).abs() < 1e-9);
        let word = |w: &str| pose(&[("text", w.into())]);
        assert_eq!(word("a").mix(word("b"), 0.4), word("a"));
        assert_eq!(word("a").mix(word("b"), 0.6), word("b"));
    }

    #[test]
    fn adding_moves_by_the_difference_from_the_rest() {
        let base = pose(&[("x", Variant::Float(10.0)), ("text", "a".into())]);
        let moved = pose(&[("x", Variant::Float(7.0)), ("text", "b".into())]);
        let rest = pose(&[("x", Variant::Float(3.0)), ("text", "c".into())]);
        let out = base.clone().add(&moved, &rest, 0.5);
        assert_eq!(number(&out, "x"), 12.0);
        assert_eq!(out.value(".", "text"), Some(&"a".into()));
        assert_eq!(base.clone().add(&moved, &Pose::default(), 1.0), base);
        // Counted from nothing, all of it is added.
        let out = base.add(&moved, &Pose::default().or_nothing(&moved), 1.0);
        assert_eq!(number(&out, "x"), 17.0);
        assert_eq!(rest.clone().or_nothing(&moved), rest);
    }

    #[test]
    fn shares_are_whole_at_a_point_and_linear_between_two() {
        let line = [0.0, 1.0, 3.0].map(|x| Vec2::new(x, 0.0));
        assert_eq!(shares(&line, Vec2::new(1.0, 0.0)), [0.0, 1.0, 0.0]);
        assert_eq!(shares(&line, Vec2::new(2.0, 0.0)), [0.0, 0.5, 0.5]);
        assert_eq!(shares(&line, Vec2::new(-9.0, 0.0)), [1.0, 0.0, 0.0]);
        assert_eq!(shares(&line, Vec2::new(9.0, 0.0)), [0.0, 0.0, 1.0]);
        let cross = [(0.0, 0.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)];
        let cross = cross.map(|(x, y)| Vec2::new(x, y));
        assert_eq!(shares(&cross, Vec2::ZERO), [1.0, 0.0, 0.0, 0.0, 0.0]);
        let corner = shares(&cross, Vec2::new(0.5, 0.5));
        assert!((corner.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        assert!(corner[1] > 0.0 && corner[1] == corner[3] && corner[2] == 0.0);
        // Two points at one place and points that are nowhere do no harm.
        assert_eq!(shares(&[Vec2::ONE, Vec2::ONE], Vec2::ZERO), [1.0, 0.0]);
        let lost = [Vec2::new(f32::NAN, 0.0), Vec2::ONE];
        assert_eq!(shares(&lost, Vec2::new(f32::NAN, 0.0)), [0.0, 1.0]);
        assert!(shares(&[], Vec2::ZERO).is_empty());
    }
}
