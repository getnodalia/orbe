// SPDX-License-Identifier: MIT
//! What a `Line2D` draws: a stripe along its points, with a width and colours that change on the
//! way, its corners and its ends, and a picture along it. Its parts do not lie on each other, so
//! that a see-through line is as see-through everywhere.

use crate::draw::number;
use crate::faces::{Corner, Faces};
use crate::texture::{Filter, Texture, Textures};
use orbe_core::{Curve, Handle, Ramp, Variant};
use orbe_math::{Color, Vec2};
use orbe_scene::{Node, SceneTree};
use std::f32::consts::PI;
use std::sync::Arc;

/// Most parts a line is split in to change along it or to repeat its picture.
const MAX_PARTS: usize = 16_384;
/// The parts of a line whose width follows a curve.
const CURVE_PARTS: usize = 48;

/// How the outer side of a corner is closed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Joint {
    Sharp,
    Cut,
    Round,
}

/// How an end is closed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Cap {
    None,
    Square,
    Round,
}

/// How a picture goes along the line.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Along {
    /// Its left side, all the way.
    Side,
    Repeated,
    Stretched,
}

/// How a line is drawn along its points.
struct Style {
    width: f32,
    closed: bool,
    curve: Curve,
    ramp: Ramp,
    joint: Joint,
    /// The widest a sharp corner gets, in widths of the line.
    sharp: f32,
    /// The pieces of half a turn.
    round: f32,
    caps: [Cap; 2],
    texture: Option<(Arc<Texture>, Filter)>,
    along: Along,
}

/// The stripe of a `Line2D` through `points`, and its colour: white when it has a `gradient`.
/// `None` when it shows nothing.
pub(crate) fn of(
    tree: &SceneTree,
    h: Handle<Node>,
    textures: &Textures,
    points: &[Vec2],
) -> Option<Faces> {
    let value = |key: &str, usual: f32| {
        let given = tree.property(h, key).and_then(number);
        given.unwrap_or(usual)
    };
    let choice = |key: &str| match tree.property(h, key) {
        Some(Variant::Int(i)) => Some(*i),
        _ => None,
    };
    let cap = |key: &str| match choice(key) {
        Some(1) => Cap::Square,
        Some(2) => Cap::Round,
        _ => Cap::None,
    };
    let style = Style {
        width: value("width", 10.0).min(1.0e6),
        closed: matches!(tree.property(h, "closed"), Some(Variant::Bool(true))),
        curve: Curve::read(tree.property(h, "width_curve")),
        ramp: Ramp::read(tree.property(h, "gradient")),
        joint: match choice("joint_mode") {
            Some(0) => Joint::Sharp,
            Some(1) => Joint::Cut,
            _ => Joint::Round,
        },
        sharp: value("sharp_limit", 2.0),
        round: value("round_precision", 8.0).clamp(1.0, 64.0).round(),
        caps: [cap("begin_cap_mode"), cap("end_cap_mode")],
        texture: crate::faces::picture(tree, h, textures),
        along: match choice("texture_mode") {
            Some(1) => Along::Repeated,
            Some(2) => Along::Stretched,
            _ => Along::Side,
        },
    };
    style.stripe(points)
}

/// A straight piece of the line.
#[derive(Clone, Copy)]
struct Piece {
    from: Vec2,
    way: Vec2,
    long: f32,
    /// How far along the whole line it begins.
    start: f32,
    /// Where its left and its right side begin and end, along it: the inner side of a corner is
    /// shorter.
    sides: [[f32; 2]; 2],
}

impl Piece {
    /// To its left, seen with the y axis up.
    fn left(&self) -> Vec2 {
        Vec2::new(-self.way.y, self.way.x)
    }
}

/// The run of a line, as what makes its corners needs it.
struct Run<'a> {
    style: &'a Style,
    total: f32,
    /// How long a picture that repeats is; 0 when none does.
    tile: f32,
    faces: Vec<[Corner; 3]>,
}

impl Style {
    fn stripe(&self, points: &[Vec2]) -> Option<Faces> {
        if self.width <= 0.0 {
            return None;
        }
        let mut pieces = self.pieces(points)?;
        let total: f32 = pieces.iter().map(|p| p.long).sum();
        if !total.is_finite() {
            return None;
        }
        let tile = match (&self.texture, self.along) {
            (Some((t, _)), Along::Repeated) if t.height() > 0 => {
                let long = self.width * t.width() as f32 / t.height() as f32;
                long.max(total / MAX_PARTS as f32)
            }
            _ => 0.0,
        };
        let mut run = Run {
            style: self,
            total,
            tile,
            faces: Vec::new(),
        };
        let last = pieces.len().checked_sub(1)?;
        for i in 0..last {
            run.join(&mut pieces, i, i + 1);
        }
        if self.closed && pieces.len() > 2 {
            run.join(&mut pieces, last, 0);
        } else {
            let [begin, end] = self.caps;
            let (first, last) = (*pieces.first()?, *pieces.last()?);
            run.cap(begin, first.from, -first.way, 0.0);
            run.cap(end, last.from + last.way * last.long, last.way, total);
        }
        let stops = self.stops(total, tile);
        for piece in &pieces {
            run.lay(piece, &stops);
        }
        run.faces
            .retain(|t| t.iter().all(|c| c.at.is_finite() && c.uv.is_finite()));
        (!run.faces.is_empty()).then(|| Faces {
            triangles: run.faces,
            texture: self.texture.clone(),
        })
    }

    /// The straight pieces between the points; `None` with no two that are apart.
    fn pieces(&self, points: &[Vec2]) -> Option<Vec<Piece>> {
        let mut places: Vec<Vec2> = points.iter().copied().filter(|p| p.is_finite()).collect();
        places.dedup();
        if self.closed && places.len() > 2 {
            if places.first() == places.last() {
                places.pop();
            }
            if places.len() > 2 {
                places.extend(places.first().copied());
            }
        }
        let mut start = 0.0;
        let mut out = Vec::with_capacity(places.len());
        for pair in places.windows(2) {
            let &[a, b] = pair else { continue };
            let long = (b - a).length();
            if !(long > 0.0 && long.is_finite()) {
                continue;
            }
            out.push(Piece {
                from: a,
                way: (b - a) * (1.0 / long),
                long,
                start,
                sides: [[0.0, long]; 2],
            });
            start += long;
        }
        (!out.is_empty()).then_some(out)
    }

    /// Half the width at `t` of the line.
    fn half(&self, t: f32) -> f32 {
        self.width / 2.0 * self.curve.at(t).max(0.0)
    }

    fn color(&self, t: f32) -> Color {
        self.ramp.at(t)
    }

    /// How far along the line something changes, in order.
    fn stops(&self, total: f32, tile: f32) -> Vec<f32> {
        let mut out: Vec<f32> = self.ramp.stops().iter().map(|(t, _)| t * total).collect();
        out.extend(self.curve.knots().iter().map(|k| k.at.x * total));
        if !self.curve.is_empty() {
            out.extend((1..CURVE_PARTS).map(|i| i as f32 / CURVE_PARTS as f32 * total));
        }
        if tile > 0.0 {
            out.extend(
                (1..=MAX_PARTS)
                    .map(|i| i as f32 * tile)
                    .take_while(|d| *d < total),
            );
        }
        out.retain(|d| *d > 0.0 && *d < total);
        out.sort_by(f32::total_cmp);
        out.dedup();
        out
    }
}

impl Run<'_> {
    /// The corner at `at`, `along` the line; `across` is 1 on its left and 0 on its right.
    fn corner(&self, at: Vec2, along: f32, across: f32, begins: f32) -> Corner {
        let t = (along / self.total).clamp(0.0, 1.0);
        let u = match self.style.along {
            Along::Side => 0.0,
            Along::Stretched => t,
            // `begins` is where the picture this is on does.
            Along::Repeated if self.tile > 0.0 => ((along - begins) / self.tile).clamp(0.0, 1.0),
            Along::Repeated => 0.0,
        };
        Corner {
            at,
            uv: Vec2::new(u, across),
            color: self.style.color(t),
        }
    }

    /// Where the picture that is at `along` begins.
    fn begins(&self, along: f32) -> f32 {
        if self.tile > 0.0 {
            (along / self.tile).floor() * self.tile
        } else {
            0.0
        }
    }

    /// Lays a piece, split where something changes.
    fn lay(&mut self, piece: &Piece, stops: &[f32]) {
        let [left, right] = piece.sides;
        let first = stops.partition_point(|d| *d <= piece.start);
        let end = piece.start + piece.long;
        let inside = stops.iter().skip(first).take_while(|d| **d < end);
        let mut cuts: Vec<f32> = inside.map(|d| d - piece.start).collect();
        cuts.extend([0.0, piece.long]);
        // Where the inner side of a corner ends.
        cuts.extend(left.into_iter().chain(right));
        cuts.sort_by(f32::total_cmp);
        cuts.dedup();
        for pair in cuts.windows(2) {
            let &[a, b] = pair else { continue };
            let begins = self.begins(piece.start + (a + b) / 2.0);
            let side = |d: f32, across: f32| {
                let [from, to] = if across > 0.5 { left } else { right };
                // The side of a corner is where the corner says, whatever the width is there.
                let (held, at) = if d <= from {
                    (from, if from > 0.0 { 0.0 } else { d })
                } else if d >= to {
                    (to, if to < piece.long { piece.long } else { d })
                } else {
                    (d, d)
                };
                let half = self.style.half((piece.start + at) / self.total);
                let out = piece.left() * (half * (across * 2.0 - 1.0));
                let place = piece.from + piece.way * held + out;
                self.corner(place, piece.start + held, across, begins)
            };
            let (al, bl, br, ar) = (side(a, 1.0), side(b, 1.0), side(b, 0.0), side(a, 0.0));
            self.add([al, bl, br]);
            self.add([al, br, ar]);
        }
    }

    /// Adds a triangle that covers something.
    fn add(&mut self, t: [Corner; 3]) {
        let [a, b, c] = t;
        if (b.at - a.at).cross(c.at - a.at) != 0.0 {
            self.faces.push(t);
        }
    }

    /// The corner between the pieces `i` and `j`: shortens their inner sides and closes the outer.
    fn join(&mut self, pieces: &mut [Piece], i: usize, j: usize) {
        let (Some(&a), Some(&b)) = (pieces.get(i), pieces.get(j)) else {
            return;
        };
        let (turn, same) = (a.way.cross(b.way), a.way.dot(b.way));
        if turn.abs() < 1.0e-5 && same > 0.0 {
            return;
        }
        let at = b.from;
        let along = a.start + a.long;
        let half = self.style.half(along / self.total);
        if half <= 0.0 {
            return;
        }
        // The side it turns to is the inner one.
        let (inner, sign) = if turn > 0.0 { (0, 1.0) } else { (1, -1.0) };
        let angle = turn.abs().atan2(same);
        let back = half * (angle / 2.0).tan();
        let room = |p: &Piece| p.sides.get(inner).map_or(0.0, |[from, to]| to - from);
        let fits = back < room(&a) && back < room(&b);
        let mut pivot = at;
        if fits {
            pivot = at - a.way * back + a.left() * (half * sign);
            let ends = pieces.get_mut(i).and_then(|p| p.sides.get_mut(inner));
            if let Some([_, to]) = ends {
                *to -= back;
            }
            let begins = pieces.get_mut(j).and_then(|p| p.sides.get_mut(inner));
            if let Some([from, _]) = begins {
                *from += back;
            }
        }
        let begins = self.begins(along - 1.0e-3 * self.tile);
        let (near, far) = if sign > 0.0 { (1.0, 0.0) } else { (0.0, 1.0) };
        let middle = self.corner(pivot, along, if fits { near } else { 0.5 }, begins);
        let (from, to) = (a.left() * -sign, b.left() * -sign);
        let mut rim = vec![at + from * half];
        match self.style.joint {
            Joint::Cut => {}
            Joint::Sharp => {
                let reach = 1.0 / (angle / 2.0).cos();
                if reach <= self.style.sharp {
                    if let Some(way) = (from + to).normalized() {
                        rim.push(at + way * (half * reach));
                    }
                }
            }
            Joint::Round => {
                let steps = (angle / (PI / self.style.round)).ceil().max(1.0) as usize;
                // It goes round the way the line turns.
                rim.extend((1..steps).map(|k| {
                    let part = k as f32 / steps as f32 * angle * sign;
                    at + turned(from, part) * half
                }));
            }
        }
        rim.push(at + to * half);
        for pair in rim.windows(2) {
            let &[p, q] = pair else { continue };
            let (p, q) = (
                self.corner(p, along, far, begins),
                self.corner(q, along, far, begins),
            );
            self.add([middle, p, q]);
        }
    }

    /// The end of the line at `at`, which goes `way` out of it.
    fn cap(&mut self, cap: Cap, at: Vec2, way: Vec2, along: f32) {
        let half = self.style.half(along / self.total);
        if cap == Cap::None || half <= 0.0 {
            return;
        }
        let begins = self.begins(along - 1.0e-3 * self.tile);
        // To the left of the line, at either end.
        let out = if along > 0.0 { way } else { -way };
        let left = Vec2::new(-out.y, out.x);
        let corner = |way_on: f32, across: f32| {
            let place = at + way * (way_on * half) + left * (across * half);
            self.corner(place, along, (across + 1.0) / 2.0, begins)
        };
        let mut made = Vec::new();
        if cap == Cap::Square {
            let (a, b) = (corner(0.0, 1.0), corner(1.0, 1.0));
            let (c, d) = (corner(1.0, -1.0), corner(0.0, -1.0));
            made.extend([[a, b, c], [a, c, d]]);
        } else {
            let steps = self.style.round.max(2.0);
            let on = |k: f32| {
                let (sin, cos) = (k / steps * PI).sin_cos();
                corner(sin, cos)
            };
            let middle = corner(0.0, 0.0);
            made.extend((0..steps as usize).map(|k| [middle, on(k as f32), on(k as f32 + 1.0)]));
        }
        for t in made {
            self.add(t);
        }
    }
}

fn turned(v: Vec2, by: f32) -> Vec2 {
    let (sin, cos) = by.sin_cos();
    Vec2::new(v.x * cos - v.y * sin, v.x * sin + v.y * cos)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_draw_list_with, render, Shape};

    fn line(points: &[f64], set: &[(&str, Variant)]) -> SceneTree {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let l = t.add_child(root, "L", "Line2D").unwrap();
        let points = points.iter().map(|f| Variant::Float(*f)).collect();
        t.set_property(l, "points", Variant::Array(points)).unwrap();
        for (key, v) in set {
            t.set_property(l, key, v.clone()).unwrap();
        }
        t
    }

    fn faces(t: &SceneTree, textures: &Textures) -> Arc<Faces> {
        let list = build_draw_list_with(t, textures);
        let [item] = &list.items[..] else {
            panic!("one item, not {}", list.items.len())
        };
        let Shape::Faces(f) = &item.shape else {
            panic!("{:?}", item.shape)
        };
        Arc::clone(f)
    }

    fn area(f: &Faces) -> f32 {
        let of = |[a, b, c]: &[Corner; 3]| (b.at - a.at).cross(c.at - a.at).abs() / 2.0;
        f.triangles.iter().map(of).sum()
    }

    fn colour(r: f32, g: f32, b: f32, a: f32) -> Variant {
        Variant::Color(Color::new(r, g, b, a))
    }

    /// A corner of 90 degrees, 10 along each side and 2 wide.
    const ELBOW: [f64; 6] = [0.0, 0.0, 10.0, 0.0, 10.0, 10.0];

    #[test]
    fn a_corner_is_closed_without_its_parts_lying_on_each_other() {
        let width = ("width", Variant::Float(2.0));
        let bare = Textures::default();
        let of = |joint: i64, points: &[f64]| {
            let set = [width.clone(), ("joint_mode", Variant::Int(joint))];
            area(&faces(&line(points, &set), &bare))
        };
        // Two stripes of 20 share a square of 1 and leave one open, which the corner closes.
        assert!((of(0, &ELBOW) - 40.0).abs() < 1e-3, "{}", of(0, &ELBOW));
        assert!((of(1, &ELBOW) - 39.5).abs() < 1e-3);
        let round = of(2, &ELBOW);
        assert!((round - 39.0 - PI / 4.0).abs() < 0.03, "{round}");
        // The same turning to the other side.
        let other = [0.0, 0.0, 10.0, 0.0, 10.0, -10.0];
        assert!((of(0, &other) - 40.0).abs() < 1e-3);
        // A corner too sharp for its limit is cut.
        let needle = [0.0, 0.0, 10.0, 0.0, 0.0, 1.0];
        let high = faces(
            &line(&needle, &[width.clone(), ("joint_mode", Variant::Int(0))]),
            &bare,
        );
        assert!(high.corners().all(|c| c.at.x < 11.5));
        // A closed one has a corner at each point.
        let square = [0.0, 0.0, 10.0, 0.0, 10.0, 10.0, 0.0, 10.0];
        let set = [
            width.clone(),
            ("joint_mode", Variant::Int(0)),
            ("closed", Variant::Bool(true)),
        ];
        let ring = area(&faces(&line(&square, &set), &bare));
        assert!((ring - (144.0 - 64.0)).abs() < 1e-3, "{ring}");
    }

    #[test]
    fn a_see_through_line_is_as_see_through_at_its_corners() {
        let set = [
            ("width", Variant::Float(6.0)),
            ("color", colour(1.0, 1.0, 1.0, 0.5)),
        ];
        let t = line(&[6.0, 6.0, 26.0, 6.0, 26.0, 26.0], &set);
        let list = build_draw_list_with(&t, &Textures::default());
        let image = render(&list, 32, 32, Color::new(0.0, 0.0, 0.0, 1.0)).unwrap();
        let on = image.pixel(12, 6).unwrap();
        for (x, y) in [(24, 7), (26, 6), (25, 8), (26, 18), (24, 9)] {
            assert_eq!(image.pixel(x, y), Some(on), "{x} {y}");
        }
    }

    #[test]
    fn the_ends_reach_out_as_they_are_told() {
        let reach = |cap: i64| {
            let set = [
                ("width", Variant::Float(4.0)),
                ("begin_cap_mode", Variant::Int(cap)),
                ("end_cap_mode", Variant::Int(cap)),
            ];
            let f = faces(&line(&[0.0, 0.0, 10.0, 0.0], &set), &Textures::default());
            let xs = f.corners().map(|c| c.at.x);
            let ends = xs.fold((9.0f32, 0.0f32), |(a, b), x| (a.min(x), b.max(x)));
            (ends, area(&f))
        };
        assert_eq!(reach(0), ((0.0, 10.0), 40.0));
        assert_eq!(reach(1), ((-2.0, 12.0), 56.0));
        let (ends, round) = reach(2);
        assert!((ends.0 + 2.0).abs() < 1e-5 && (ends.1 - 12.0).abs() < 1e-5);
        assert!((round - 40.0 - PI * 4.0).abs() < 0.4, "{round}");
    }

    #[test]
    fn colours_and_width_change_along_the_line() {
        let ramp = vec![colour(1.0, 0.0, 0.0, 1.0), colour(0.0, 0.0, 1.0, 1.0)];
        let curve = [(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)];
        let curve = curve.map(|(x, y)| Variant::Vec2(Vec2::new(x, y)));
        let set = [
            ("width", Variant::Float(4.0)),
            ("gradient", Variant::Array(ramp)),
            ("width_curve", Variant::Array(curve.to_vec())),
            // The gradient takes its place.
            ("color", colour(0.0, 1.0, 0.0, 1.0)),
        ];
        let f = faces(&line(&[0.0, 0.0, 10.0, 0.0], &set), &Textures::default());
        assert!((area(&f) - 20.0).abs() < 1e-3, "a diamond");
        for c in f.corners() {
            let t = c.at.x / 10.0;
            assert!((c.color.r - (1.0 - t)).abs() < 1e-5 && c.color.g == 0.0);
            assert!((c.at.y.abs() - 2.0 * (1.0 - (2.0 * t - 1.0).abs())).abs() < 1e-5);
        }
    }

    #[test]
    fn a_picture_goes_along_the_line() {
        let mut textures = Textures::default();
        let dots = Texture::from_rgba8(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]).unwrap();
        textures.insert("dots.png", dots);
        let with = |mode: i64| {
            let set = [
                ("width", Variant::Float(4.0)),
                ("texture", Variant::from("dots.png")),
                ("texture_mode", Variant::Int(mode)),
            ];
            let t = line(&[0.0, 8.0, 32.0, 8.0], &set);
            let list = build_draw_list_with(&t, &textures);
            let image = render(&list, 32, 16, Color::new(0.0, 0.0, 0.0, 1.0)).unwrap();
            let red = |x: u32| image.pixel(x, 8).unwrap()[0] == 255;
            (0..32).filter(|x| red(*x)).collect::<Vec<u32>>()
        };
        assert_eq!(with(0).len(), 32, "its left side all along");
        assert_eq!(with(2), (0..16).collect::<Vec<u32>>());
        // 8 long, as it is twice as wide as high.
        let repeated: Vec<u32> = (0..32).filter(|x| x % 8 < 4).collect();
        assert_eq!(with(1), repeated);
    }

    #[test]
    fn hard_lines_do_no_harm() {
        let set = [
            ("width", Variant::Float(50.0)),
            ("joint_mode", Variant::Int(0)),
            ("round_precision", Variant::Int(i64::MAX)),
            ("sharp_limit", Variant::Float(f64::INFINITY)),
            ("begin_cap_mode", Variant::Int(2)),
        ];
        for points in [
            &[0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0][..],
            &[0.0, 0.0, 0.0, 0.0],
            &[0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 2.0, 0.0, 0.0, 0.0],
            &[1e30, 0.0, -1e30, 1e30, 3.0, 3.0],
        ] {
            for closed in [false, true] {
                let mut set = set.to_vec();
                set.push(("closed", Variant::Bool(closed)));
                let t = line(points, &set);
                let list = build_draw_list_with(&t, &Textures::default());
                render(&list, 16, 16, Color::new(0.0, 0.0, 0.0, 1.0)).unwrap();
            }
        }
    }
}
