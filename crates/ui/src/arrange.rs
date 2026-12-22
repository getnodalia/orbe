// SPDX-License-Identifier: MIT
//! Containers that share or break up their room: `FlowContainer` (children one after another, on a
//! new line when they do not fit), `SplitContainer` (two children and a grip between them) and
//! `AspectRatioContainer` (children kept in proportion).

use crate::{across, constant, flags, num, stretch, vertical, Placed, EXPAND};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};
use std::ops::Range;

fn int(tree: &SceneTree, h: Handle<Node>, key: &str, default: i64) -> i64 {
    match tree.property(h, key) {
        Some(Variant::Int(i)) => *i,
        _ => default,
    }
}

fn flag(tree: &SceneTree, h: Handle<Node>, key: &str) -> bool {
    matches!(tree.property(h, key), Some(Variant::Bool(true)))
}

/// `v` as (along, across) the direction children follow, or back.
fn turned(vertical: bool, v: Vec2) -> Vec2 {
    if vertical {
        Vec2::new(v.y, v.x)
    } else {
        v
    }
}

/// The gaps between a flow's children and between its lines.
fn flow_gaps(tree: &SceneTree, h: Handle<Node>) -> Vec2 {
    let gaps = Vec2::new(
        constant(tree, h, "h_separation", 4.0).max(0.0),
        constant(tree, h, "v_separation", 4.0).max(0.0),
    );
    turned(vertical(tree, h), gaps)
}

/// Which children go on each line, given their (along, across) sizes.
fn flow_lines(sizes: &[Vec2], gap: f32, room: f32) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut used = 0.0f32;
    for (i, s) in sizes.iter().enumerate() {
        if i > start && used + gap + s.x > room {
            lines.push(start..i);
            start = i;
            used = s.x;
        } else {
            used += s.x + if i > start { gap } else { 0.0 };
        }
    }
    if start < sizes.len() {
        lines.push(start..sizes.len());
    }
    lines
}

fn thickness(line: &[Vec2]) -> f32 {
    line.iter().fold(0.0, |m, s| m.max(s.y))
}

/// The room a flow needs: its longest child, and the lines it takes when `room` long (one line
/// while that is unknown).
pub(crate) fn flow_min(
    tree: &SceneTree,
    h: Handle<Node>,
    mins: &[Vec2],
    room: Option<f32>,
) -> Vec2 {
    let v = vertical(tree, h);
    let sizes: Vec<Vec2> = mins.iter().map(|m| turned(v, *m)).collect();
    let gaps = flow_gaps(tree, h);
    let lines = flow_lines(&sizes, gaps.x, room.unwrap_or(f32::INFINITY));
    let across: f32 = lines
        .iter()
        .filter_map(|l| sizes.get(l.clone()))
        .map(thickness)
        .sum();
    let longest = sizes.iter().fold(0.0f32, |m, s| m.max(s.x));
    let between = gaps.y * lines.len().saturating_sub(1) as f32;
    turned(v, Vec2::new(longest, across + between))
}

/// Where each child of a flow goes.
pub(crate) fn flow(
    tree: &SceneTree,
    h: Handle<Node>,
    kids: &[Handle<Node>],
    mins: &[Vec2],
    size: Vec2,
) -> Vec<Placed> {
    let v = vertical(tree, h);
    let sizes: Vec<Vec2> = mins.iter().map(|m| turned(v, *m)).collect();
    let gaps = flow_gaps(tree, h);
    let room = turned(v, size).x;
    let (along_key, across_key) = if v {
        ("size_flags_vertical", "size_flags_horizontal")
    } else {
        ("size_flags_horizontal", "size_flags_vertical")
    };
    let lines = flow_lines(&sizes, gaps.x, room);
    let last = lines.len().saturating_sub(1);
    let mut out = Vec::new();
    let mut top = 0.0f32;
    for (n, line) in lines.into_iter().enumerate() {
        let on = sizes.get(line.clone()).unwrap_or(&[]);
        let who = kids.get(line).unwrap_or(&[]);
        let thick = thickness(on);
        let used: f32 =
            on.iter().map(|s| s.x).sum::<f32>() + gaps.x * on.len().saturating_sub(1) as f32;
        let spare = (room - used).max(0.0);
        let share = |k: Handle<Node>| {
            if flags(tree, k, along_key) & EXPAND != 0 {
                stretch(tree, k)
            } else {
                0.0
            }
        };
        let total: f32 = who.iter().map(|k| share(*k)).sum();
        let own = int(tree, h, "alignment", 0);
        // The last of several lines may have an alignment of its own.
        let align = match int(tree, h, "last_wrap_alignment", 0) {
            a @ 1..=3 if n == last && n > 0 => a - 1,
            _ => own,
        };
        let mut x = match align {
            _ if total > 0.0 => 0.0,
            1 => spare / 2.0,
            2 => spare,
            _ => 0.0,
        };
        for (k, s) in who.iter().zip(on) {
            let length = s.x
                + if total > 0.0 {
                    spare * share(*k) / total
                } else {
                    0.0
                };
            let (y, across) = across(flags(tree, *k, across_key), thick, s.y);
            out.push(Placed {
                position: turned(v, Vec2::new(x, top + y)),
                size: turned(v, Vec2::new(length, across)),
            });
            x += length + gaps.x;
        }
        top += thick + gaps.y;
    }
    out
}

/// The grip between the two children of a `SplitContainer`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Split {
    /// Whether the children are one above the other.
    pub vertical: bool,
    /// Where the grip starts, along the container.
    pub at: f32,
    /// How thick it is.
    pub gap: f32,
    /// Where it starts when `split_offset` is zero.
    base: f32,
    /// The least and the most `at` can be.
    range: (f32, f32),
}

impl Split {
    /// The `split_offset` that puts the grip's start as near as it goes to `at`.
    pub fn offset_for(&self, at: f32) -> f32 {
        if at.is_finite() {
            at.max(self.range.0).min(self.range.1).max(0.0) - self.base
        } else {
            self.at - self.base
        }
    }
}

/// How thick a split's grip is.
pub(crate) fn split_gap(tree: &SceneTree, h: Handle<Node>) -> f32 {
    if int(tree, h, "dragger_visibility", 0) == 2 {
        0.0
    } else {
        constant(tree, h, "separation", 12.0).max(0.0)
    }
}

/// The room a split needs for its children.
pub(crate) fn split_min(tree: &SceneTree, h: Handle<Node>, mins: &[Vec2]) -> Vec2 {
    let v = vertical(tree, h);
    let gap = if mins.len() > 1 {
        split_gap(tree, h)
    } else {
        0.0
    };
    let sum = mins.iter().take(2).fold(Vec2::ZERO, |m, s| {
        let s = turned(v, *s);
        Vec2::new(m.x + s.x, m.y.max(s.y))
    });
    turned(v, Vec2::new(sum.x + gap, sum.y))
}

/// Where the grip and the two children of a split go.
pub(crate) fn split(
    tree: &SceneTree,
    h: Handle<Node>,
    kids: [Handle<Node>; 2],
    mins: [Vec2; 2],
    size: Vec2,
) -> (Split, [Placed; 2]) {
    let v = vertical(tree, h);
    let gap = split_gap(tree, h);
    let room = turned(v, size);
    let [first, second] = mins.map(|m| turned(v, m).x);
    let most = (room.x - gap - second).max(first);
    let key = if v {
        "size_flags_vertical"
    } else {
        "size_flags_horizontal"
    };
    let [a, b] = kids.map(|k| {
        if flags(tree, k, key) & EXPAND != 0 {
            stretch(tree, k)
        } else {
            0.0
        }
    });
    let base = if a > 0.0 && b > 0.0 {
        (room.x - gap) * a / (a + b)
    } else if a > 0.0 {
        most
    } else {
        first
    };
    let offset = if flag(tree, h, "collapsed") {
        0.0
    } else {
        num(tree.property(h, "split_offset")).unwrap_or(0.0)
    };
    let at = (base + offset).max(first).min(most);
    let after = at + gap;
    let grip = Split {
        vertical: v,
        at,
        gap,
        base,
        range: (first, most),
    };
    let part = |from: f32, length: f32| Placed {
        position: turned(v, Vec2::new(from, 0.0)),
        size: turned(v, Vec2::new(length, room.y)),
    };
    (
        grip,
        [part(0.0, at), part(after, (room.x - after).max(0.0))],
    )
}

/// The rectangle an `AspectRatioContainer` of `size` gives a child that needs `min`.
pub(crate) fn aspect(tree: &SceneTree, h: Handle<Node>, min: Vec2, size: Vec2) -> Placed {
    let ratio = num(tree.property(h, "ratio"))
        .filter(|r| *r > 0.0)
        .unwrap_or(1.0)
        .clamp(0.001, 1000.0);
    let wide = Vec2::new(size.x, size.x / ratio);
    let tall = Vec2::new(size.y * ratio, size.y);
    let fitted = match int(tree, h, "stretch_mode", 2) {
        0 => wide,
        1 => tall,
        3 if wide.y < size.y => tall,
        3 => wide,
        _ if wide.y > size.y => tall,
        _ => wide,
    };
    // Grown in proportion when the child needs more.
    let width = fitted.x.max(min.x).max(min.y * ratio);
    let s = Vec2::new(width, width / ratio);
    let along = |key: &str, room: f32| match int(tree, h, key, 1) {
        0 => 0.0,
        2 => room,
        _ => room / 2.0,
    };
    Placed {
        position: Vec2::new(
            along("alignment_horizontal", size.x - s.x),
            along("alignment_vertical", size.y - s.y),
        ),
        size: s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout;

    fn vec(x: f32, y: f32) -> Variant {
        Variant::Vec2(Vec2::new(x, y))
    }

    fn scene(kind: &str, size: (f32, f32), kids: &[(f32, f32)]) -> (SceneTree, Vec<Handle<Node>>) {
        let mut t = SceneTree::new("Root", kind).unwrap();
        let r = t.root();
        t.set_property(r, "size", vec(size.0, size.1)).unwrap();
        let kids = kids
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let k = t.add_child(r, &format!("K{i}"), "Control").unwrap();
                t.set_property(k, "custom_minimum_size", vec(m.0, m.1))
                    .unwrap();
                k
            })
            .collect();
        (t, kids)
    }

    fn set(t: &mut SceneTree, h: Handle<Node>, key: &str, v: Variant) {
        t.set_property(h, key, v).unwrap();
    }

    fn at(t: &SceneTree, h: Handle<Node>) -> [f32; 4] {
        let p = layout(t).get(h).unwrap();
        [p.position.x, p.position.y, p.size.x, p.size.y]
    }

    #[test]
    fn a_flow_starts_a_new_line_when_a_child_does_not_fit() {
        let (mut t, k) = scene(
            "HFlowContainer",
            (100.0, 200.0),
            &[(40.0, 10.0), (40.0, 20.0), (40.0, 10.0)],
        );
        assert_eq!(at(&t, k[0]), [0.0, 0.0, 40.0, 20.0]);
        assert_eq!(at(&t, k[1]), [44.0, 0.0, 40.0, 20.0]);
        assert_eq!(at(&t, k[2]), [0.0, 24.0, 40.0, 10.0]);
        let r = t.root();
        set(&mut t, r, "alignment", Variant::Int(2));
        assert_eq!(at(&t, k[1])[0], 60.0);
        assert_eq!(at(&t, k[2])[0], 60.0);
        set(&mut t, r, "last_wrap_alignment", Variant::Int(2));
        assert_eq!(at(&t, k[2])[0], 30.0);
        set(&mut t, k[2], "size_flags_horizontal", Variant::Int(3));
        assert_eq!(at(&t, k[2]), [0.0, 24.0, 100.0, 10.0]);
    }

    #[test]
    fn a_vertical_flow_fills_columns() {
        let (t, k) = scene(
            "VFlowContainer",
            (100.0, 50.0),
            &[(30.0, 30.0), (20.0, 30.0)],
        );
        assert_eq!(at(&t, k[1]), [34.0, 0.0, 20.0, 30.0]);
    }

    #[test]
    fn a_flow_in_a_box_pushes_down_what_follows_its_lines() {
        let mut t = SceneTree::new("Root", "VBoxContainer").unwrap();
        let r = t.root();
        set(&mut t, r, "size", vec(100.0, 300.0));
        let f = t.add_child(r, "F", "HFlowContainer").unwrap();
        for i in 0..4 {
            let k = t.add_child(f, &format!("K{i}"), "Control").unwrap();
            set(&mut t, k, "custom_minimum_size", vec(45.0, 20.0));
        }
        let after = t.add_child(r, "After", "Control").unwrap();
        assert_eq!(at(&t, after)[1], 48.0);
    }

    #[test]
    fn a_split_shares_its_room_and_its_grip_stops_at_the_minimums() {
        let (mut t, k) = scene(
            "HSplitContainer",
            (200.0, 50.0),
            &[(30.0, 10.0), (40.0, 10.0)],
        );
        let r = t.root();
        assert_eq!(at(&t, k[0]), [0.0, 0.0, 30.0, 50.0]);
        assert_eq!(at(&t, k[1]), [42.0, 0.0, 158.0, 50.0]);
        set(&mut t, r, "split_offset", Variant::Int(50));
        assert_eq!(at(&t, k[1]), [92.0, 0.0, 108.0, 50.0]);
        let s = layout(&t).split(r).unwrap();
        assert_eq!((s.at, s.offset_for(100.0)), (80.0, 70.0));
        assert_eq!(s.offset_for(-500.0), 0.0);
        assert_eq!(s.offset_for(1.0e9), 118.0);
        assert_eq!(s.offset_for(f32::NAN), 50.0);
        set(&mut t, r, "collapsed", Variant::Bool(true));
        assert_eq!(at(&t, k[0])[2], 30.0);
        for h in &k {
            set(&mut t, *h, "size_flags_horizontal", Variant::Int(3));
        }
        assert_eq!(at(&t, k[0])[2], 94.0, "both expand: halves");
        set(&mut t, k[1], "visible", Variant::Bool(false));
        assert_eq!(at(&t, k[0]), [0.0, 0.0, 200.0, 50.0], "alone, all of it");
        assert!(layout(&t).split(r).is_none());
    }

    #[test]
    fn a_split_too_small_for_its_children_grows() {
        let (t, k) = scene(
            "VSplitContainer",
            (10.0, 10.0),
            &[(30.0, 30.0), (40.0, 30.0)],
        );
        assert_eq!(at(&t, t.root()), [0.0, 0.0, 40.0, 72.0]);
        assert_eq!(at(&t, k[1]), [0.0, 42.0, 40.0, 30.0]);
    }

    #[test]
    fn an_aspect_ratio_is_kept() {
        let (mut t, k) = scene("AspectRatioContainer", (200.0, 100.0), &[(0.0, 0.0)]);
        let r = t.root();
        assert_eq!(at(&t, k[0]), [50.0, 0.0, 100.0, 100.0]);
        set(&mut t, r, "stretch_mode", Variant::Int(3));
        assert_eq!(at(&t, k[0]), [0.0, -50.0, 200.0, 200.0]);
        set(&mut t, r, "stretch_mode", Variant::Int(2));
        set(&mut t, r, "alignment_horizontal", Variant::Int(2));
        assert_eq!(at(&t, k[0]), [100.0, 0.0, 100.0, 100.0]);
        set(&mut t, r, "ratio", Variant::Float(f64::NAN));
        assert_eq!(at(&t, k[0]), [100.0, 0.0, 100.0, 100.0]);
    }
}
