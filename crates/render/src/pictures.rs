// SPDX-License-Identifier: MIT
//! Which part of a picture goes where in a control: `TextureRect`, `TextureButton`,
//! `NinePatchRect` and `TextureProgressBar`.

use crate::draw::FULL_UV;
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};

/// Properties that name an image file.
pub const PICTURE_KEYS: [&str; 10] = [
    "texture",
    "texture_normal",
    "texture_pressed",
    "texture_hover",
    "texture_disabled",
    "texture_focused",
    "texture_under",
    "texture_progress",
    "texture_over",
    "icon",
];

/// Every image file the node `h` names: those of [`PICTURE_KEYS`] and the icons of its rows.
pub fn picture_paths(tree: &SceneTree, h: Handle<Node>) -> Vec<&str> {
    let named = |key: &str| match tree.property(h, key) {
        Some(Variant::Str(s)) if !s.is_empty() => Some(s.as_str()),
        _ => None,
    };
    let mut out: Vec<&str> = PICTURE_KEYS.iter().filter_map(|k| named(k)).collect();
    // The boxes of its own theme and those that are its own.
    if let Some(Variant::Dict(theme)) = tree.property(h, "theme") {
        out.extend(orbe_scene::theme_pictures(theme));
    }
    if let Some(node) = tree.node(h) {
        const STYLES: &str = "theme_override_styles/";
        let own = node.properties().range(STYLES.to_string()..);
        out.extend(
            own.take_while(|(key, _)| key.starts_with(STYLES))
                .filter_map(|(_, style)| orbe_scene::style_picture(style)),
        );
    }
    out.extend(shot_pictures(tree, h));
    out.extend(
        (0..orbe_ui::row_count(tree, h)).filter_map(|row| named(&format!("item_{row}/icon"))),
    );
    out
}

/// The pictures the runs of an animated sprite list of their own (`animations`).
fn shot_pictures(tree: &SceneTree, h: Handle<Node>) -> Vec<&str> {
    let Some(Variant::Dict(runs)) = tree.property(h, "animations") else {
        return Vec::new();
    };
    runs.values()
        .filter_map(|run| match run {
            Variant::Dict(run) => run.get("frames"),
            _ => None,
        })
        .filter_map(|shots| match shots {
            Variant::Array(shots) => Some(shots),
            _ => None,
        })
        .flatten()
        .filter_map(|shot| match shot {
            Variant::Dict(shot) => match shot.get("texture") {
                Some(Variant::Str(s)) if !s.is_empty() => Some(s.as_str()),
                _ => None,
            },
            _ => None,
        })
        .take(MAX_SHOT_PICTURES)
        .collect()
}

/// Most pictures the runs of one sprite are read for.
const MAX_SHOT_PICTURES: usize = 1024;

/// Most tiles one picture is repeated into; past that it is stretched.
const MAX_TILES: f32 = 4096.0;

/// A piece of a picture: where it goes (x, y, width, height) and what part of the picture it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Piece {
    pub to: [f32; 4],
    pub uv: [f32; 4],
}

fn whole(x: f32, y: f32, s: Vec2) -> Piece {
    Piece {
        to: [x, y, s.x, s.y],
        uv: FULL_UV,
    }
}

/// How a picture of `natural` size covers a control of `size`, for a `stretch_mode`.
pub(crate) fn stretched(natural: Vec2, size: Vec2, mode: i64) -> Vec<Piece> {
    if natural.x <= 0.0 || natural.y <= 0.0 || size.x <= 0.0 || size.y <= 0.0 {
        return Vec::new();
    }
    let ratio = Vec2::new(size.x / natural.x, size.y / natural.y);
    let scaled = |k: f32| Vec2::new(natural.x * k, natural.y * k);
    let centred = |s: Vec2| whole((size.x - s.x) / 2.0, (size.y - s.y) / 2.0, s);
    match mode {
        1 if ratio.x.ceil() * ratio.y.ceil() <= MAX_TILES => {
            let mut out = Vec::new();
            for row in 0..ratio.y.ceil() as usize {
                for col in 0..ratio.x.ceil() as usize {
                    let (x, y) = (col as f32 * natural.x, row as f32 * natural.y);
                    // The last of each row and column is cut.
                    let (w, h) = ((size.x - x).min(natural.x), (size.y - y).min(natural.y));
                    out.push(Piece {
                        to: [x, y, w, h],
                        uv: [0.0, 0.0, w / natural.x, h / natural.y],
                    });
                }
            }
            out
        }
        2 => vec![whole(0.0, 0.0, natural)],
        3 => vec![centred(natural)],
        4 => vec![whole(0.0, 0.0, scaled(ratio.x.min(ratio.y)))],
        5 => vec![centred(scaled(ratio.x.min(ratio.y)))],
        6 => {
            let big = scaled(ratio.x.max(ratio.y));
            let (u, v) = (size.x / big.x, size.y / big.y);
            vec![Piece {
                to: [0.0, 0.0, size.x, size.y],
                uv: [
                    (1.0 - u) / 2.0,
                    (1.0 - v) / 2.0,
                    (1.0 + u) / 2.0,
                    (1.0 + v) / 2.0,
                ],
            }]
        }
        _ => vec![whole(0.0, 0.0, size)],
    }
}

/// Mirrors the pieces of a picture inside a control of `size`.
pub(crate) fn flipped(pieces: &mut [Piece], size: Vec2, across: bool, down: bool) {
    for p in pieces {
        let [x, y, w, h] = p.to;
        if across {
            p.to[0] = size.x - x - w;
            p.uv.swap(0, 2);
        }
        if down {
            p.to[1] = size.y - y - h;
            p.uv.swap(1, 3);
        }
    }
}

/// Where the cuts of one axis fall on the control and on the picture.
fn cuts(size: f32, natural: f32, start: f32, end: f32) -> ([f32; 4], [f32; 4]) {
    // Margins longer than the control or the picture shrink together.
    let fit = |room: f32| {
        let k = (room / (start + end).max(room)).min(1.0);
        (start * k, end * k)
    };
    let (a, b) = fit(size);
    let (u, v) = fit(natural);
    (
        [0.0, a, size - b, size],
        [0.0, u / natural, 1.0 - v / natural, 1.0],
    )
}

/// Where one axis of a part is drawn: start and length on the control, and the picture's span.
/// `source` is the length of that span in the picture's pixels.
fn tiles(to: [f32; 2], uv: [f32; 2], source: f32, mode: i64) -> Vec<([f32; 2], [f32; 2])> {
    let ([a, b], [u, v]) = (to, uv);
    let room = b - a;
    if !(1..=2).contains(&mode) || source <= 0.0 || room / source > MAX_TILES {
        return vec![([a, room], uv)];
    }
    let fit = mode == 2;
    let count = if fit {
        (room / source).round().max(1.0)
    } else {
        (room / source).ceil()
    };
    let step = if fit { room / count } else { source };
    (0..count as usize)
        .map(|i| {
            let at = a + i as f32 * step;
            let long = (b - at).min(step);
            ([at, long], [u, u + (v - u) * (long / step)])
        })
        .collect()
}

/// A picture whose corners keep their size, whose edges stretch along one axis and whose middle
/// stretches along both. `margins` are left, top, right and bottom, in the picture's pixels.
/// `modes` say how the parts that grow are filled, across and down: stretched (0), repeated with
/// the last one cut (1) or repeated a whole number of times (2).
pub(crate) fn nine(
    natural: Vec2,
    size: Vec2,
    margins: [f32; 4],
    centre: bool,
    modes: [i64; 2],
) -> Vec<Piece> {
    if natural.x <= 0.0 || natural.y <= 0.0 || size.x <= 0.0 || size.y <= 0.0 {
        return Vec::new();
    }
    let [left, top, right, bottom] = margins.map(|m| m.max(0.0));
    let (xs, us) = cuts(size.x, natural.x, left, right);
    let (ys, vs) = cuts(size.y, natural.y, top, bottom);
    let mut out = Vec::new();
    for (row, (y, v)) in ys.windows(2).zip(vs.windows(2)).enumerate() {
        for (col, (x, u)) in xs.windows(2).zip(us.windows(2)).enumerate() {
            let ([x0, x1], [u0, u1], [y0, y1], [v0, v1]) = (x, u, y, v) else {
                continue;
            };
            if x1 > x0 && y1 > y0 && (centre || (row, col) != (1, 1)) {
                let across = if col == 1 { modes[0] } else { 0 };
                let down = if row == 1 { modes[1] } else { 0 };
                let xs = tiles([*x0, *x1], [*u0, *u1], (u1 - u0) * natural.x, across);
                let ys = tiles([*y0, *y1], [*v0, *v1], (v1 - v0) * natural.y, down);
                // Too many repeats and the part is stretched instead.
                if (xs.len() * ys.len()) as f32 > MAX_TILES {
                    out.push(Piece {
                        to: [*x0, *y0, x1 - x0, y1 - y0],
                        uv: [*u0, *v0, *u1, *v1],
                    });
                    continue;
                }
                for &([y, h], [v0, v1]) in &ys {
                    for &([x, w], [u0, u1]) in &xs {
                        out.push(Piece {
                            to: [x, y, w, h],
                            uv: [u0, v0, u1, v1],
                        });
                    }
                }
            }
        }
    }
    out
}

/// Most cells along one side a picture is cut into to fill it round a centre.
const MAX_SECTORS: usize = 128;

/// The part of `whole` a `TextureProgressBar` shows when `done` (0 to 1) full, for its
/// `fill_mode`: from a side, from the middle out, or as a sweep round `centre` (in the same
/// coordinates as `whole`) from `start` degrees clockwise from the top, over `span` degrees.
/// A sweep is made of runs of small cells, so its edge is as fine as the picture, up to
/// [`MAX_SECTORS`] cells a side.
pub(crate) fn filled(
    whole: Piece,
    cells: Vec2,
    mode: i64,
    done: f32,
    centre: Vec2,
    (start, span): (f32, f32),
) -> Vec<Piece> {
    let done = if done.is_finite() {
        done.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if done <= 0.0 {
        return Vec::new();
    }
    match mode {
        0 => vec![cut(whole, [0.0, 0.0, done, 1.0])],
        1 => vec![cut(whole, [1.0 - done, 0.0, 1.0, 1.0])],
        2 => vec![cut(whole, [0.0, 0.0, 1.0, done])],
        3 => vec![cut(whole, [0.0, 1.0 - done, 1.0, 1.0])],
        6 => vec![cut(whole, [0.5 - done / 2.0, 0.0, 0.5 + done / 2.0, 1.0])],
        7 => vec![cut(whole, [0.0, 0.5 - done / 2.0, 1.0, 0.5 + done / 2.0])],
        _ => swept(whole, cells, mode, done, centre, (start, span)),
    }
}

/// The rectangle `[x0, y0, x1, y1]` of a piece, in fractions of it.
fn cut(p: Piece, [x0, y0, x1, y1]: [f32; 4]) -> Piece {
    let [x, y, w, h] = p.to;
    let [u0, v0, u1, v1] = p.uv;
    let at = |a: f32, b: f32, k: f32| a + (b - a) * k;
    Piece {
        to: [x + w * x0, y + h * y0, w * (x1 - x0), h * (y1 - y0)],
        uv: [
            at(u0, u1, x0),
            at(v0, v1, y0),
            at(u0, u1, x1),
            at(v0, v1, y1),
        ],
    }
}

fn swept(
    whole: Piece,
    cells: Vec2,
    mode: i64,
    done: f32,
    centre: Vec2,
    (start, span): (f32, f32),
) -> Vec<Piece> {
    let span = span.clamp(0.0, 360.0) * done;
    let [x, y, w, h] = whole.to;
    let count = |n: f32| (n.max(1.0) as usize).min(MAX_SECTORS);
    let (cols, rows) = (count(cells.x), count(cells.y));
    let inside = |col: usize, row: usize| {
        let px = x + (col as f32 + 0.5) / cols as f32 * w - centre.x;
        let py = y + (row as f32 + 0.5) / rows as f32 * h - centre.y;
        // Degrees clockwise from the top.
        let angle = px.atan2(-py).to_degrees();
        let turned = match mode {
            5 => start - angle,
            8 => angle - (start - span / 2.0),
            _ => angle - start,
        };
        turned.rem_euclid(360.0) <= span
    };
    let mut out = Vec::new();
    for row in 0..rows {
        let mut from = None;
        for col in 0..=cols {
            let lit = col < cols && inside(col, row);
            match from {
                None if lit => from = Some(col),
                Some(first) if !lit => {
                    out.push(cut(
                        whole,
                        [
                            first as f32 / cols as f32,
                            row as f32 / rows as f32,
                            col as f32 / cols as f32,
                            (row + 1) as f32 / rows as f32,
                        ],
                    ));
                    from = None;
                }
                _ => {}
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }

    #[test]
    fn each_mode_puts_the_picture_where_it_says() {
        let to = |mode| stretched(v(10.0, 20.0), v(100.0, 40.0), mode)[0].to;
        assert_eq!(to(0), [0.0, 0.0, 100.0, 40.0]);
        assert_eq!(to(2), [0.0, 0.0, 10.0, 20.0]);
        assert_eq!(to(3), [45.0, 10.0, 10.0, 20.0]);
        assert_eq!(to(4), [0.0, 0.0, 20.0, 40.0]);
        assert_eq!(to(5), [40.0, 0.0, 20.0, 40.0]);
        let covered = stretched(v(10.0, 20.0), v(100.0, 40.0), 6);
        assert_eq!(covered[0].to, [0.0, 0.0, 100.0, 40.0]);
        assert_eq!(covered[0].uv, [0.0, 0.4, 1.0, 0.6]);
    }

    #[test]
    fn tiles_are_cut_at_the_edge_and_bounded() {
        let t = stretched(v(10.0, 10.0), v(25.0, 10.0), 1);
        assert_eq!(t.len(), 3);
        assert_eq!(t[2].to, [20.0, 0.0, 5.0, 10.0]);
        assert_eq!(t[2].uv, [0.0, 0.0, 0.5, 1.0]);
        let mut mirrored = t.clone();
        flipped(&mut mirrored, v(25.0, 10.0), true, false);
        assert_eq!(mirrored[2].to, [0.0, 0.0, 5.0, 10.0]);
        assert_eq!(mirrored[2].uv, [0.5, 0.0, 0.0, 1.0]);
        assert_eq!(stretched(v(1.0, 1.0), v(1.0e6, 1.0e6), 1).len(), 1);
        assert!(stretched(v(0.0, 1.0), v(5.0, 5.0), 1).is_empty());
    }

    #[test]
    fn nine_pieces_can_repeat_the_growing_parts() {
        // A middle of 10 picture pixels over 25: two and a half repeats, or three squeezed.
        let cut = nine(v(30.0, 30.0), v(45.0, 30.0), [10.0; 4], true, [1, 0]);
        let top: Vec<_> = cut.iter().filter(|p| p.to[1] == 0.0).collect();
        assert_eq!(top.len(), 5);
        assert!((top[3].to[0] - 30.0).abs() < 1e-4 && (top[3].to[2] - 5.0).abs() < 1e-4);
        assert!((top[3].uv[2] - 0.5).abs() < 1e-5);
        let fit = nine(v(30.0, 30.0), v(45.0, 30.0), [10.0; 4], true, [2, 0]);
        let top: Vec<_> = fit.iter().filter(|p| p.to[1] == 0.0).collect();
        assert_eq!(top.len(), 5);
        assert!((top[1].to[2] - 25.0 / 3.0).abs() < 1e-4);
        // Too many repeats are stretched.
        let big = nine(v(30.0, 30.0), v(1e6, 1e6), [10.0; 4], true, [1, 1]);
        assert_eq!(big.len(), 9);
    }

    #[test]
    fn nine_pieces_keep_the_corners() {
        let n = nine(v(30.0, 30.0), v(100.0, 50.0), [10.0; 4], true, [0; 2]);
        assert_eq!(n.len(), 9);
        assert_eq!(n[0].to, [0.0, 0.0, 10.0, 10.0]);
        assert_eq!(n[4].to, [10.0, 10.0, 80.0, 30.0]);
        assert_eq!(n[8].to, [90.0, 40.0, 10.0, 10.0]);
        assert_eq!(
            nine(v(30.0, 30.0), v(100.0, 50.0), [10.0; 4], false, [0; 2]).len(),
            8
        );
        // No margins: the whole picture, once.
        assert_eq!(
            nine(v(30.0, 30.0), v(9.0, 9.0), [0.0; 4], true, [0; 2]).len(),
            1
        );
        // Margins larger than the control share it.
        let tight = nine(v(30.0, 30.0), v(10.0, 10.0), [10.0; 4], true, [0; 2]);
        assert_eq!(tight.len(), 4);
        assert_eq!(tight[3].to, [5.0, 5.0, 5.0, 5.0]);
    }
}
