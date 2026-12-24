// SPDX-License-Identifier: MIT
//! The geometry of a drawing: its transforms, the outlines of its shapes and of their strokes.

use std::f32::consts::{PI, TAU};

/// Most points all the outlines of one drawing may have.
pub(crate) const MAX_POINTS: usize = 1_000_000;

pub(crate) type Point = [f32; 2];

/// `[a, b, c, d, e, f]` as SVG writes `matrix()`.
#[derive(Clone, Copy)]
pub(crate) struct Matrix(pub [f32; 6]);

impl Matrix {
    pub const IDENTITY: Matrix = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub fn apply(self, [x, y]: Point) -> Point {
        let [a, b, c, d, e, f] = self.0;
        [a * x + c * y + e, b * x + d * y + f]
    }

    /// `self` after `inner`.
    pub fn times(self, inner: Matrix) -> Matrix {
        let [a, b, c, d, e, f] = self.0;
        let [g, h, i, j, k, l] = inner.0;
        Matrix([
            a * g + c * h,
            b * g + d * h,
            a * i + c * j,
            b * i + d * j,
            a * k + c * l + e,
            b * k + d * l + f,
        ])
    }

    pub fn inverse(self) -> Option<Matrix> {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        if !det.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        Some(Matrix([
            d / det,
            -b / det,
            -c / det,
            a / det,
            (c * f - d * e) / det,
            (b * e - a * f) / det,
        ]))
    }

    /// How much it magnifies, roughly.
    pub fn scale(self) -> f32 {
        let [a, b, c, d, ..] = self.0;
        (a * d - b * c).abs().sqrt().min(1e6)
    }

    /// Reads a `transform` attribute; what is not understood ends the list.
    pub fn parse(text: &str) -> Matrix {
        let mut out = Matrix::IDENTITY;
        let mut rest = text;
        while let Some((name, after)) = rest.split_once('(') {
            let Some((args, after)) = after.split_once(')') else {
                break;
            };
            rest = after;
            let v = numbers(args);
            let at = |i: usize, default: f32| v.get(i).copied().unwrap_or(default);
            let one = match name.trim_start_matches([',', ' ', '\n', '\t', '\r']).trim() {
                "matrix" => Matrix([
                    at(0, 1.0),
                    at(1, 0.0),
                    at(2, 0.0),
                    at(3, 1.0),
                    at(4, 0.0),
                    at(5, 0.0),
                ]),
                "translate" => Matrix([1.0, 0.0, 0.0, 1.0, at(0, 0.0), at(1, 0.0)]),
                "scale" => Matrix([at(0, 1.0), 0.0, 0.0, at(1, at(0, 1.0)), 0.0, 0.0]),
                "rotate" => {
                    let (s, c) = at(0, 0.0).to_radians().sin_cos();
                    let (x, y) = (at(1, 0.0), at(2, 0.0));
                    Matrix([c, s, -s, c, x - c * x + s * y, y - s * x - c * y])
                }
                "skewX" => Matrix([1.0, 0.0, at(0, 0.0).to_radians().tan(), 1.0, 0.0, 0.0]),
                "skewY" => Matrix([1.0, at(0, 0.0).to_radians().tan(), 0.0, 1.0, 0.0, 0.0]),
                _ => break,
            };
            out = out.times(one);
        }
        out
    }
}

/// Reads numbers off the front of SVG text, where separators are optional wherever the next
/// number starts unambiguously.
pub(crate) struct Scanner<'a>(pub &'a str);

impl Scanner<'_> {
    fn blank(&mut self) {
        self.0 = self
            .0
            .trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
    }

    pub fn number(&mut self) -> Option<f32> {
        self.blank();
        let bytes = self.0.as_bytes();
        let digit = |i: usize| bytes.get(i).is_some_and(u8::is_ascii_digit);
        let sign = |i: usize| matches!(bytes.get(i), Some(b'+' | b'-'));
        let mut end = usize::from(sign(0));
        while digit(end) {
            end += 1;
        }
        if bytes.get(end) == Some(&b'.') {
            end += 1;
            while digit(end) {
                end += 1;
            }
        }
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            let digits = end + 1 + usize::from(sign(end + 1));
            if digit(digits) {
                end = digits;
                while digit(end) {
                    end += 1;
                }
            }
        }
        let value: f32 = self.0.get(..end)?.parse().ok()?;
        self.0 = self.0.get(end..)?;
        value.is_finite().then_some(value)
    }

    /// A flag of an arc: a single `0` or `1`, which may touch what follows.
    fn flag(&mut self) -> Option<bool> {
        self.blank();
        let value = match self.0.as_bytes().first() {
            Some(b'0') => false,
            Some(b'1') => true,
            _ => return None,
        };
        self.0 = self.0.get(1..)?;
        Some(value)
    }

    fn command(&mut self) -> Option<char> {
        self.blank();
        let c = self.0.chars().next().filter(char::is_ascii_alphabetic)?;
        self.0 = self.0.get(1..)?;
        Some(c)
    }
}

pub(crate) fn numbers(text: &str) -> Vec<f32> {
    let mut scan = Scanner(text);
    std::iter::from_fn(|| scan.number()).take(4096).collect()
}

/// One continuous line of an outline.
#[derive(Default, Clone)]
pub(crate) struct Line {
    pub points: Vec<Point>,
    pub closed: bool,
}

/// Builds outlines in the drawing's own units, cutting curves finely enough for `scale`.
pub(crate) struct Outline {
    pub lines: Vec<Line>,
    current: Line,
    at: Point,
    scale: f32,
    /// Points still allowed.
    left: usize,
}

impl Outline {
    pub fn new(scale: f32, left: usize) -> Outline {
        Outline {
            lines: Vec::new(),
            current: Line::default(),
            at: [0.0; 2],
            scale,
            left,
        }
    }

    fn push(&mut self, p: Point) {
        if self.left > 0 && p.iter().all(|v| v.is_finite()) {
            self.left -= 1;
            self.current.points.push(p);
        }
    }

    pub fn move_to(&mut self, p: Point) {
        self.end(false);
        self.at = p;
        self.push(p);
    }

    pub fn line_to(&mut self, p: Point) {
        if self.current.points.is_empty() {
            self.push(self.at);
        }
        self.at = p;
        self.push(p);
    }

    pub fn end(&mut self, closed: bool) {
        let mut line = std::mem::take(&mut self.current);
        line.closed = closed;
        if closed {
            if let Some(start) = line.points.first() {
                self.at = *start;
            }
        }
        if line.points.len() > 1 {
            self.lines.push(line);
        }
    }

    /// How many pieces a curve about `length` long is cut into.
    fn pieces(&self, length: f32) -> u32 {
        ((length * self.scale).abs().sqrt() * 2.0).clamp(4.0, 96.0) as u32
    }

    pub fn cubic(&mut self, c1: Point, c2: Point, to: Point) {
        let from = self.at;
        let n = self.pieces(distance(from, c1) + distance(c1, c2) + distance(c2, to));
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            let mix = |k: usize| {
                [from, c1, c2, to]
                    .iter()
                    .zip(w)
                    .map(|(p, w)| p.get(k).copied().unwrap_or(0.0) * w)
                    .sum()
            };
            self.line_to([mix(0), mix(1)]);
        }
    }

    fn quadratic(&mut self, c: Point, to: Point) {
        let third = |a: Point| {
            [
                a[0] + (c[0] - a[0]) * 2.0 / 3.0,
                a[1] + (c[1] - a[1]) * 2.0 / 3.0,
            ]
        };
        self.cubic(third(self.at), third(to), to);
    }

    /// Part of an ellipse from angle `from` turning `sweep`, its axes turned by `tilt`.
    pub fn turn(&mut self, centre: Point, radii: Point, tilt: f32, from: f32, sweep: f32) {
        let n = self.pieces(sweep.abs() * radii[0].max(radii[1])).max(8);
        let (s, c) = tilt.sin_cos();
        for i in 1..=n {
            let (y, x) = (from + sweep * i as f32 / n as f32).sin_cos();
            let (x, y) = (x * radii[0], y * radii[1]);
            self.line_to([centre[0] + c * x - s * y, centre[1] + s * x + c * y]);
        }
    }

    /// The path command `A`, by the construction in the SVG specification (B.2.4).
    fn arc(&mut self, radii: Point, tilt: f32, large: bool, clockwise: bool, to: Point) {
        let from = self.at;
        let (mut rx, mut ry) = (radii[0].abs(), radii[1].abs());
        if rx < 1e-6 || ry < 1e-6 || from == to {
            self.line_to(to);
            return;
        }
        let tilt = tilt.to_radians();
        let (s, c) = tilt.sin_cos();
        let half = [(from[0] - to[0]) / 2.0, (from[1] - to[1]) / 2.0];
        let p = [c * half[0] + s * half[1], -s * half[0] + c * half[1]];
        let grow = (p[0] / rx).powi(2) + (p[1] / ry).powi(2);
        if grow > 1.0 {
            rx *= grow.sqrt();
            ry *= grow.sqrt();
        }
        let under = (rx * p[1]).powi(2) + (ry * p[0]).powi(2);
        let k = (((rx * ry).powi(2) - under) / under).max(0.0).sqrt();
        let k = if large == clockwise { -k } else { k };
        let q = [k * rx * p[1] / ry, -k * ry * p[0] / rx];
        let centre = [
            c * q[0] - s * q[1] + (from[0] + to[0]) / 2.0,
            s * q[0] + c * q[1] + (from[1] + to[1]) / 2.0,
        ];
        let start = ((p[1] - q[1]) / ry).atan2((p[0] - q[0]) / rx);
        let end = ((-p[1] - q[1]) / ry).atan2((-p[0] - q[0]) / rx);
        let mut sweep = (end - start).rem_euclid(TAU);
        if !clockwise && sweep > 0.0 {
            sweep -= TAU;
        }
        self.turn(centre, [rx, ry], tilt, start, sweep);
        self.line_to(to);
    }

    /// The `d` of a path. As the specification asks, it is drawn up to the first mistake.
    pub fn path(&mut self, d: &str) {
        let _ = self.commands(&mut Scanner(d));
        self.end(false);
    }

    fn commands(&mut self, scan: &mut Scanner) -> Option<()> {
        let mut command = scan.command()?;
        if !matches!(command, 'M' | 'm') {
            return None;
        }
        // The last control point, for `S` and `T` to mirror.
        let mut cubic_control: Option<Point> = None;
        let mut quad_control: Option<Point> = None;
        loop {
            if self.left == 0 {
                return None;
            }
            let relative = command.is_ascii_lowercase();
            let at = self.at;
            let base = if relative { at } else { [0.0; 2] };
            let point =
                |scan: &mut Scanner| Some([scan.number()? + base[0], scan.number()? + base[1]]);
            let mirror =
                |c: Option<Point>| c.map_or(at, |c| [2.0 * at[0] - c[0], 2.0 * at[1] - c[1]]);
            let mut next_cubic = None;
            let mut next_quad = None;
            match command.to_ascii_uppercase() {
                'M' => {
                    let p = point(scan)?;
                    self.move_to(p);
                    // Further pairs after a move are lines.
                    command = if relative { 'l' } else { 'L' };
                }
                'L' => {
                    let p = point(scan)?;
                    self.line_to(p);
                }
                'H' => {
                    let x = scan.number()? + base[0];
                    self.line_to([x, at[1]]);
                }
                'V' => {
                    let y = scan.number()? + base[1];
                    self.line_to([at[0], y]);
                }
                'C' => {
                    let (c1, c2, to) = (point(scan)?, point(scan)?, point(scan)?);
                    self.cubic(c1, c2, to);
                    next_cubic = Some(c2);
                }
                'S' => {
                    let (c2, to) = (point(scan)?, point(scan)?);
                    self.cubic(mirror(cubic_control), c2, to);
                    next_cubic = Some(c2);
                }
                'Q' => {
                    let (c, to) = (point(scan)?, point(scan)?);
                    self.quadratic(c, to);
                    next_quad = Some(c);
                }
                'T' => {
                    let to = point(scan)?;
                    let c = mirror(quad_control);
                    self.quadratic(c, to);
                    next_quad = Some(c);
                }
                'A' => {
                    let radii = [scan.number()?, scan.number()?];
                    let tilt = scan.number()?;
                    let (large, clockwise) = (scan.flag()?, scan.flag()?);
                    let to = point(scan)?;
                    self.arc(radii, tilt, large, clockwise, to);
                }
                'Z' => self.end(true),
                _ => return None,
            }
            cubic_control = next_cubic;
            quad_control = next_quad;
            match scan.command() {
                Some(c) => command = c,
                None => {
                    scan.blank();
                    if scan.0.is_empty() || matches!(command, 'Z' | 'z') {
                        return None;
                    }
                }
            }
        }
    }

    pub fn points_left(&self) -> usize {
        self.left
    }
}

fn distance(a: Point, b: Point) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Cap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Join {
    Miter,
    Round,
    Bevel,
}

pub(crate) struct Pen {
    pub width: f32,
    pub cap: Cap,
    pub join: Join,
    pub miter_limit: f32,
}

/// The area a stroke covers, as pieces that all turn the same way, so that filling them with the
/// non-zero rule gives their union.
pub(crate) fn stroke(lines: &[Line], pen: &Pen, scale: f32) -> Vec<Vec<Point>> {
    let half = pen.width / 2.0;
    let mut pieces = Vec::new();
    let mut add = |mut piece: Vec<Point>| {
        let area: f32 = piece
            .iter()
            .zip(piece.iter().cycle().skip(1))
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
            .sum();
        if area < 0.0 {
            piece.reverse();
        }
        pieces.push(piece);
    };
    let sides = ((half * scale).abs().sqrt() * 4.0).clamp(8.0, 64.0) as u32;
    let round = |centre: Point| -> Vec<Point> {
        (0..sides)
            .map(|i| {
                let (s, c) = (TAU * i as f32 / sides as f32).sin_cos();
                [centre[0] + c * half, centre[1] + s * half]
            })
            .collect()
    };
    for line in lines {
        let mut points = line.points.clone();
        points.dedup_by(|a, b| distance(*a, *b) < 1e-5);
        if line.closed && points.len() > 1 {
            if let (Some(a), Some(b)) = (points.first().copied(), points.last().copied()) {
                if distance(a, b) < 1e-5 {
                    points.pop();
                }
            }
        }
        let n = points.len();
        if n < 2 {
            continue;
        }
        let segments = if line.closed { n } else { n - 1 };
        let at = |i: usize| points.get(i % n).copied().unwrap_or_default();
        let way = |i: usize| {
            let (a, b) = (at(i), at(i + 1));
            let length = distance(a, b).max(1e-9);
            [(b[0] - a[0]) / length, (b[1] - a[1]) / length]
        };
        let off = |p: Point, d: Point, k: f32| [p[0] - d[1] * k, p[1] + d[0] * k];
        for i in 0..segments {
            let (d, mut a, mut b) = (way(i), at(i), at(i + 1));
            if !line.closed && pen.cap == Cap::Square {
                if i == 0 {
                    a = [a[0] - d[0] * half, a[1] - d[1] * half];
                }
                if i + 1 == segments {
                    b = [b[0] + d[0] * half, b[1] + d[1] * half];
                }
            }
            add(vec![
                off(a, d, half),
                off(b, d, half),
                off(b, d, -half),
                off(a, d, -half),
            ]);
        }
        let joints = if line.closed { 0..n } else { 1..n - 1 };
        for i in joints {
            let (into, out) = (way((i + n - 1) % n), way(i));
            let cross = into[0] * out[1] - into[1] * out[0];
            let dot = into[0] * out[0] + into[1] * out[1];
            let turn = cross.atan2(dot).abs();
            if turn < 1e-3 {
                continue;
            }
            // Gentle turns, as in a cut curve, need no more than the bevel.
            if pen.join == Join::Round && turn > PI / 16.0 {
                add(round(at(i)));
                continue;
            }
            let side = if cross > 0.0 { -half } else { half };
            let (p, a, b) = (at(i), off(at(i), into, side), off(at(i), out, side));
            // The miter's length over the width is 1 / cos(turn / 2).
            let reach = (turn / 2.0).cos();
            if pen.join == Join::Miter && reach > 1.0 / pen.miter_limit.max(1.0) {
                let mid = [(a[0] + b[0]) / 2.0 - p[0], (a[1] + b[1]) / 2.0 - p[1]];
                let tip = 1.0 / (reach * reach);
                add(vec![p, a, [p[0] + mid[0] * tip, p[1] + mid[1] * tip], b]);
            } else {
                add(vec![p, a, b]);
            }
        }
        if !line.closed && pen.cap == Cap::Round {
            add(round(at(0)));
            add(round(at(n - 1)));
        }
    }
    pieces
}
