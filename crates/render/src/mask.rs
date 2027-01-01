// SPDX-License-Identifier: MIT
//! The region that what a node draws covers, in convex pieces that do not overlap: what its
//! children are cut to when it masks them (`clip_children`). A picture counts where it is at least
//! half opaque.

use crate::clip::convex;
use crate::draw::{DrawItem, Shape};
use crate::mesh::triangulate;
use crate::texture::{Filter, Texture};
use orbe_math::{Transform2D, Vec2};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Weak};

/// Most places of a picture that are looked at: a line of text is long and low, so it is all of
/// them together that count.
const MOST_CELLS: f32 = 65_536.0;

/// The alpha from which a picture counts.
const SOLID: f32 = 0.5;

/// The pieces that `items` cover, in the scene.
pub(crate) fn of(items: &[DrawItem]) -> Vec<Vec<Vec2>> {
    items
        .iter()
        .flat_map(|item| moved(pieces(&item.shape), item.world))
        .collect()
}

/// `pieces` taken by `world`.
pub(crate) fn moved(mut pieces: Vec<Vec<Vec2>>, world: Transform2D) -> Vec<Vec<Vec2>> {
    for p in pieces.iter_mut().flatten() {
        *p = world.apply(*p);
    }
    pieces
}

fn pieces(shape: &Shape) -> Vec<Vec<Vec2>> {
    match shape {
        Shape::Rect(_) => vec![shape.corners().into_owned()],
        Shape::Polygon(points) if convex(points) => vec![points.clone()],
        Shape::Polygon(points) => triangulate(points)
            .unwrap_or_default()
            .into_iter()
            .map(|t| t.iter().filter_map(|i| points.get(*i).copied()).collect())
            .collect(),
        Shape::Faces(faces) => faces
            .triangles
            .iter()
            .map(|t| t.iter().map(|c| c.at).collect())
            .collect(),
        Shape::Sprite {
            size,
            texture,
            filter,
            uv,
        } => {
            let whole = kept(texture, *filter, *uv);
            let sized = |p: &Vec2| Vec2::new(p.x * size.x, p.y * size.y);
            whole
                .iter()
                .map(|piece| piece.iter().map(sized).collect())
                .collect()
        }
    }
}

/// What a part of a picture covers, in a square of one by one.
type Seen = Rc<Vec<Vec<Vec2>>>;

/// A part of a picture, how it is sampled and what it covers.
type Kept = (Weak<Texture>, Filter, [f32; 4], Seen);

/// Most pictures whose pieces are kept.
const MOST_KEPT: usize = 32;

thread_local! {
    /// The pieces of the pictures looked at last: a mask is the same picture frame after frame.
    static KEPT: RefCell<Vec<Kept>> =
        const { RefCell::new(Vec::new()) };
}

/// [`picture`] in a square of one by one, looked at once.
fn kept(texture: &Arc<Texture>, filter: Filter, uv: [f32; 4]) -> Seen {
    KEPT.with_borrow_mut(|all| {
        all.retain(|k| k.0.strong_count() > 0);
        let same = |k: &Kept| {
            std::ptr::eq(k.0.as_ptr(), Arc::as_ptr(texture)) && k.1 == filter && k.2 == uv
        };
        if let Some(k) = all.iter().find(|k| same(k)) {
            return Rc::clone(&k.3);
        }
        let seen = Rc::new(picture(Vec2::ONE, texture, filter, uv));
        if all.len() >= MOST_KEPT {
            all.remove(0);
        }
        all.push((Arc::downgrade(texture), filter, uv, Rc::clone(&seen)));
        seen
    })
}

/// What a picture covers: squares where it is solid, joined as far as they go, and along its edge
/// the line where it is half so.
fn picture(size: Vec2, texture: &Texture, filter: Filter, uv: [f32; 4]) -> Vec<Vec<Vec2>> {
    let [u0, v0, u1, v1] = uv;
    let texels = |part: f32, all: u32| (part.abs() * all as f32).round().max(1.0) as u32;
    let (wide, high) = (
        texels(u1 - u0, texture.width()),
        texels(v1 - v0, texture.height()),
    );
    let fewer = (MOST_CELLS / (wide as f32 * high as f32)).sqrt().min(1.0);
    let cells = |all: u32| ((all as f32 * fewer) as u32).clamp(1, MOST_CELLS as u32);
    let (columns, rows) = (cells(wide), cells(high));
    let read = |filter: Filter, x: f32, y: f32| {
        let (u, v) = (x / columns as f32, y / rows as f32);
        let [_, _, _, a] = texture.sample(u0 + (u1 - u0) * u, v0 + (v1 - v0) * v, filter);
        a
    };
    let place = |x: f32, y: f32| Vec2::new(size.x * x / columns as f32, size.y * y / rows as f32);
    // Texels that keep their edges are in or out whole, unless the picture has soft ones, as
    // letters do.
    let crisp = |x: u32, y: u32| {
        let a = read(Filter::Nearest, x as f32 + 0.5, y as f32 + 0.5);
        !(0.05..=0.95).contains(&a)
    };
    let blocky = !filter.is_smooth()
        && columns == wide
        && rows == high
        && (0..rows).all(|y| (0..columns).all(|x| crisp(x, y)));
    let alpha = |x: f32, y: f32| read(if blocky { filter } else { Filter::Linear }, x, y);
    let mut out = Vec::new();
    // The runs of solid squares that reach the row before: from, to and the row they began.
    let mut open: Vec<(u32, u32, u32)> = Vec::new();
    let close = |out: &mut Vec<Vec<Vec2>>, (from, to, top): (u32, u32, u32), end: u32| {
        let (a, b, c, d) = (from as f32, to as f32, top as f32, end as f32);
        out.push(vec![place(a, c), place(b, c), place(b, d), place(a, d)]);
    };
    let line = |y: u32| -> Vec<f32> { (0..=columns).map(|x| alpha(x as f32, y as f32)).collect() };
    let mut above = if blocky { Vec::new() } else { line(0) };
    for y in 0..rows {
        let below = if blocky { Vec::new() } else { line(y + 1) };
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for x in 0..columns {
            let solid = if blocky {
                alpha(x as f32 + 0.5, y as f32 + 0.5) >= SOLID
            } else {
                let of = |line: &[f32], x: u32| line.get(x as usize).copied().unwrap_or(0.0);
                let ring = [
                    (x, y, of(&above, x)),
                    (x + 1, y, of(&above, x + 1)),
                    (x + 1, y + 1, of(&below, x + 1)),
                    (x, y + 1, of(&below, x)),
                ];
                let solid = ring.iter().all(|c| c.2 >= SOLID);
                if !solid && ring.iter().any(|c| c.2 >= SOLID) {
                    out.push(edge(&ring).into_iter().map(|p| place(p.x, p.y)).collect());
                }
                solid
            };
            match runs.last_mut() {
                Some(run) if solid && run.1 == x => run.1 = x + 1,
                _ if solid => runs.push((x, x + 1)),
                _ => {}
            }
        }
        // A run like the one above it goes on; the others end here.
        let went_on: Vec<(u32, u32, u32)> = runs
            .iter()
            .map(|(from, to)| {
                let same = open.iter().find(|o| (o.0, o.1) == (*from, *to));
                (*from, *to, same.map_or(y, |o| o.2))
            })
            .collect();
        for run in open.iter().filter(|o| !went_on.contains(o)) {
            close(&mut out, *run, y);
        }
        open = went_on;
        above = below;
    }
    for run in open {
        close(&mut out, run, rows);
    }
    out
}

/// The part of a square where the alpha between its corners is solid.
fn edge(ring: &[(u32, u32, f32); 4]) -> Vec<Vec2> {
    let mut out = Vec::with_capacity(6);
    let next = ring.iter().cycle().skip(1);
    for (a, b) in ring.iter().zip(next) {
        let at = |c: &(u32, u32, f32)| Vec2::new(c.0 as f32, c.1 as f32);
        if a.2 >= SOLID {
            out.push(at(a));
        }
        if (a.2 >= SOLID) != (b.2 >= SOLID) {
            out.push(at(a) + (at(b) - at(a)) * ((SOLID - a.2) / (b.2 - a.2)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(pieces: &[Vec<Vec2>]) -> f32 {
        pieces
            .iter()
            .map(|p| {
                let next = p.iter().cycle().skip(1);
                p.iter().zip(next).map(|(a, b)| a.cross(*b)).sum::<f32>() / 2.0
            })
            .sum()
    }

    fn with_alpha(n: u32, f: impl Fn(u32, u32) -> u8) -> Texture {
        let bytes: Vec<u8> = (0..n * n)
            .flat_map(|i| [255, 255, 255, f(i % n, i / n)])
            .collect();
        Texture::from_rgba8(n, n, &bytes).unwrap()
    }

    #[test]
    fn a_round_picture_covers_its_disc_and_a_full_one_all() {
        for n in [32u32, 300] {
            let middle = n as f32 / 2.0;
            let disc = with_alpha(n, |x, y| {
                let (x, y) = (x as f32 + 0.5 - middle, y as f32 + 0.5 - middle);
                let inside = (middle * 0.8 - x.hypot(y) + 0.5).clamp(0.0, 1.0);
                (inside * 255.0) as u8
            });
            let whole = with_alpha(n, |_, _| 255);
            for filter in [Filter::Linear, Filter::Nearest] {
                let size = Vec2::new(10.0, 10.0);
                let got = area(&picture(size, &disc, filter, [0.0, 0.0, 1.0, 1.0]));
                let want = std::f32::consts::PI * 16.0;
                assert!(
                    (got - want).abs() < want * 0.02,
                    "{n} {filter:?}: {got} {want}"
                );
                // The other way round, as a flipped sprite shows it.
                let back = area(&picture(size, &disc, filter, [1.0, 0.0, 0.0, 1.0]));
                assert!((got - back).abs() < 0.2);
                let all = picture(size, &whole, filter, [0.0, 0.0, 1.0, 1.0]);
                assert_eq!(all.len(), 1);
                assert!((area(&all) - 100.0).abs() < 1e-3);
            }
        }
        // Soft edges make a smooth line even when the picture is crisp; hard ones keep their steps.
        let sloped = |t: &Texture| {
            let all = picture(Vec2::ONE, t, Filter::Nearest, [0.0, 0.0, 1.0, 1.0]);
            all.iter().any(|p| {
                let next = p.iter().cycle().skip(1);
                p.iter().zip(next).any(|(a, b)| a.x != b.x && a.y != b.y)
            })
        };
        let slope = |soft: bool| {
            with_alpha(16, |x, y| match (x + y).cmp(&15) {
                std::cmp::Ordering::Less => 255,
                std::cmp::Ordering::Equal if soft => 128,
                _ => 0,
            })
        };
        assert!(sloped(&slope(true)) && !sloped(&slope(false)));
        let none = with_alpha(8, |_, _| 10);
        assert!(picture(Vec2::ONE, &none, Filter::Linear, [0.0, 0.0, 1.0, 1.0]).is_empty());
    }

    #[test]
    fn a_picture_is_looked_at_once_and_grows_with_what_shows_it() {
        let sprite = |size: f32, texture: &Arc<Texture>| Shape::Sprite {
            size: Vec2::new(size, size),
            texture: Arc::clone(texture),
            filter: Filter::Linear,
            uv: [0.0, 0.0, 1.0, 1.0],
        };
        let full = Arc::new(with_alpha(8, |_, _| 255));
        for size in [10.0, 4.0] {
            assert!((area(&pieces(&sprite(size, &full))) - size * size).abs() < 1e-3);
        }
        let uv = [0.0, 0.0, 1.0, 1.0];
        let first = kept(&full, Filter::Linear, uv);
        assert!(Rc::ptr_eq(&first, &kept(&full, Filter::Linear, uv)));
        assert!(!Rc::ptr_eq(&first, &kept(&full, Filter::Nearest, uv)));
        for _ in 0..50 {
            kept(&Arc::new(with_alpha(2, |_, _| 255)), Filter::Linear, uv);
        }
        assert!(KEPT.with_borrow(|all| all.len()) <= 3);
    }

    #[test]
    fn a_dented_polygon_is_covered_once() {
        let arrow = [(0.0, 0.0), (10.0, 5.0), (0.0, 10.0), (3.0, 5.0)];
        let arrow = arrow.map(|(x, y)| Vec2::new(x, y)).to_vec();
        let pieces = pieces(&Shape::Polygon(arrow));
        assert_eq!(pieces.len(), 2);
        let sum: f32 = pieces
            .iter()
            .map(|p| area(std::slice::from_ref(p)).abs())
            .sum();
        assert!((sum - 35.0).abs() < 1e-3, "{sum}");
    }
}
