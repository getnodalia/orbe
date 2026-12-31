// SPDX-License-Identifier: MIT
//! Where an emitter has been. Its particles stay where they were let go (unless `local_coords` is
//! on), so each has to know where its emitter was when it was born. The places are kept in the
//! runtime property `emitter_path`, a list of `[time, x axis, y axis, z axis, origin]`.

use orbe_core::{Handle, Variant};
use orbe_math::{Mat4, Vec3};
use orbe_scene::{Node, SceneTree};

use crate::flag;

/// The property the places are kept in.
const KEY: &str = "emitter_path";
/// How many places a lifetime is remembered with.
const PLACES: f64 = 120.0;
/// Most places that are read.
const MOST: usize = 256;

/// The places an emitter has been at, in order of time.
#[derive(Clone, Debug, Default)]
pub(crate) struct Path {
    places: Vec<(f64, Mat4)>,
    local: bool,
}

fn read_place(v: &Variant) -> Option<(f64, Mat4)> {
    let Variant::Array(parts) = v else {
        return None;
    };
    let [Variant::Float(t), Variant::Vec3(x), Variant::Vec3(y), Variant::Vec3(z), Variant::Vec3(o)] =
        parts.as_slice()
    else {
        return None;
    };
    let whole = t.is_finite() && [x, y, z, o].iter().all(|v| v.is_finite());
    let column = |v: &Vec3, w: f32| [v.x, v.y, v.z, w];
    whole.then(|| {
        let cols = [
            column(x, 0.0),
            column(y, 0.0),
            column(z, 0.0),
            column(o, 1.0),
        ];
        (*t, Mat4 { cols })
    })
}

fn write_place(t: f64, m: &Mat4) -> Variant {
    let axes = m.axes().map(Variant::Vec3);
    Variant::Array(std::iter::once(Variant::Float(t)).chain(axes).collect())
}

impl Path {
    pub(crate) fn read(tree: &SceneTree, h: Handle<Node>) -> Path {
        let local = flag(tree, h, "local_coords", false);
        let places = match tree.property(h, KEY) {
            Some(Variant::Array(all)) if !local => {
                all.iter().take(MOST).filter_map(read_place).collect()
            }
            _ => Vec::new(),
        };
        Path { places, local }
    }

    /// Whether the particles move along with their emitter.
    pub(crate) fn follows(&self) -> bool {
        self.local
    }

    /// Where the emitter was at `time`; `None` when it is not known.
    pub(crate) fn at(&self, time: f64) -> Option<Mat4> {
        let after = self.places.partition_point(|(t, _)| *t <= time);
        let before = after.checked_sub(1).and_then(|i| self.places.get(i));
        match (before, self.places.get(after)) {
            (Some((from, a)), Some((to, b))) => {
                let part = ((time - from) / (to - from)) as f32;
                let mut m = *a;
                for (column, other) in m.cols.iter_mut().zip(&b.cols) {
                    for (v, w) in column.iter_mut().zip(other) {
                        *v += (w - *v) * part;
                    }
                }
                Some(m)
            }
            (Some((_, only)), None) | (None, Some((_, only))) => Some(*only),
            (None, None) => None,
        }
    }
}

/// Notes that the emitter `h` is at `world` at `time`, and forgets what is older than a
/// `lifetime`. `fresh` begins a new path.
pub(crate) fn note(
    tree: &mut SceneTree,
    h: Handle<Node>,
    time: f64,
    world: &Mat4,
    lifetime: f64,
    fresh: bool,
) {
    let mut path = Path::read(tree, h);
    if path.local {
        tree.remove_property(h, KEY);
        return;
    }
    let places = &mut path.places;
    if fresh {
        places.clear();
    }
    let n = places.len();
    let earlier = n.checked_sub(2).and_then(|i| places.get(i)).copied();
    if let Some((t, m)) = places.last_mut() {
        let still = *m == *world && earlier.is_some_and(|(_, e)| e == *world);
        let close = earlier.is_some_and(|(e, _)| time - e < lifetime / PLACES);
        if still || close || time <= *t {
            (*t, *m) = (time.max(*t), *world);
        } else {
            places.push((time, *world));
        }
    } else {
        places.push((time, *world));
    }
    // One place from before the oldest particle was born stays, to know what comes after it.
    let old = places.partition_point(|(t, _)| *t <= time - lifetime);
    places.drain(..old.saturating_sub(1));
    let list = places.iter().map(|(t, m)| write_place(*t, m)).collect();
    let _ = tree.set_property(h, KEY, Variant::Array(list));
}
