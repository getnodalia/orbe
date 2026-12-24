// SPDX-License-Identifier: MIT
//! Walkable surfaces joined into one map, and the shortest ways across it.
//!
//! A map is made of [`Area`]s, each a mesh of convex polygons. Polygons that share an edge are
//! neighbours. So are the open edges of two areas when they lie closer than the map's margin. A way
//! is found from polygon to polygon with A*, pulled tight as seen from above, and then given the
//! height of every edge it crosses, so it follows slopes and steps.

use orbe_math::Vec3;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

/// Most polygons a map holds; the rest are left out.
pub const MAX_POLYGONS: usize = 60_000;
/// Most corners of one polygon.
const MAX_CORNERS: usize = 64;
/// Most neighbours looked for along one open edge.
const MAX_JOINS: usize = 64;
/// How far a corner may be from a straight line and still be on it.
const STRAIGHT: f32 = 1e-3;

/// A walkable surface: convex polygons over shared vertices, already in the map's space.
#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    /// The corners the polygons are made of.
    pub vertices: Vec<Vec3>,
    /// Each polygon as places in `vertices`, all of them turning the same way.
    pub polygons: Vec<Vec<usize>>,
    /// Who may walk here: a way only uses areas that share a bit with the layers it asks for.
    pub layers: u32,
    /// What walking into the area costs, as a distance.
    pub enter_cost: f32,
    /// What each unit walked here costs.
    pub travel_cost: f32,
    /// Whether its open edges are joined to those of other areas nearby.
    pub joins: bool,
}

impl Default for Area {
    fn default() -> Self {
        Area {
            vertices: Vec::new(),
            polygons: Vec::new(),
            layers: 1,
            enter_cost: 0.0,
            travel_cost: 1.0,
            joins: true,
        }
    }
}

/// A step from one point to another where there is nothing to walk on: a jump, a ladder, a door.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    /// Where it starts.
    pub start: Vec3,
    /// Where it ends.
    pub end: Vec3,
    /// Whether it can also be taken from its end to its start.
    pub both_ways: bool,
    /// Who may take it, as in [`Area::layers`].
    pub layers: u32,
    /// What taking it costs, as a distance.
    pub enter_cost: f32,
    /// What each unit of it costs.
    pub travel_cost: f32,
}

/// How far apart things may be and still be joined.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Margins {
    /// Between the open edges of two areas.
    pub edges: f32,
    /// Between the end of a link and the nearest polygon.
    pub links: f32,
}

/// How the points of a way are chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Shape {
    /// The tightest way around the corners.
    #[default]
    Corners,
    /// Through the middle of every edge that is crossed.
    Middles,
    /// Where the search went into each polygon.
    Raw,
}

#[derive(Clone, Copy, Debug)]
struct Door {
    to: usize,
    left: Vec3,
    right: Vec3,
}

#[derive(Clone, Debug)]
struct Polygon {
    /// Only the two ends of a link.
    corners: Vec<Vec3>,
    area: usize,
    doors: Vec<Door>,
}

#[derive(Clone, Copy, Debug)]
struct Rules {
    layers: u32,
    enter_cost: f32,
    travel_cost: f32,
}

impl Rules {
    fn new(layers: u32, enter_cost: f32, travel_cost: f32) -> Rules {
        Rules {
            layers,
            enter_cost: positive(enter_cost),
            travel_cost: positive(travel_cost),
        }
    }
}

fn positive(n: f32) -> f32 {
    if n.is_finite() {
        n.max(0.0)
    } else {
        0.0
    }
}

/// The areas and links of a scene, joined.
#[derive(Clone, Debug, Default)]
pub struct Map {
    /// The links come after the polygons of the areas.
    polygons: Vec<Polygon>,
    /// How many of them can be walked on.
    walkable: usize,
    areas: Vec<Rules>,
}

fn on_segment(p: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let ab = b - a;
    let long = ab.length_squared();
    if long <= 0.0 {
        return a;
    }
    a + ab * ((p - a).dot(ab) / long).clamp(0.0, 1.0)
}

fn on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    if let Some(n) = (b - a).cross(c - a).normalized() {
        let q = p - n * (p - a).dot(n);
        let inside = |u: Vec3, v: Vec3| (v - u).cross(q - u).dot(n) >= 0.0;
        if inside(a, b) && inside(b, c) && inside(c, a) {
            return q;
        }
    }
    [(a, b), (b, c), (c, a)]
        .into_iter()
        .map(|(u, v)| on_segment(p, u, v))
        .min_by(|x, y| {
            (*x - p)
                .length_squared()
                .total_cmp(&(*y - p).length_squared())
        })
        .unwrap_or(a)
}

/// Twice the area from `a` to `b` to `c`, as seen from above.
fn turn(a: Vec3, b: Vec3, c: Vec3) -> f32 {
    (b.x - a.x) * (c.z - a.z) - (b.z - a.z) * (c.x - a.x)
}

/// Which side of the line from `a` to `b` the point `c` is on: nothing when it is on the line, as
/// near as numbers this size tell.
fn side(a: Vec3, b: Vec3, c: Vec3) -> f32 {
    let t = turn(a, b, c);
    let far = |p: Vec3| (p.x - a.x).hypot(p.z - a.z);
    if t.abs() <= 1e-5 * far(b) * far(c) {
        0.0
    } else {
        t
    }
}

/// Whether `new` narrows what is seen from `apex` past `old`, turning `way`. Of two points one behind
/// the other the nearer is the corner.
fn inward(apex: Vec3, old: Vec3, new: Vec3, way: f32) -> bool {
    let turned = side(apex, old, new) * way;
    let far = |p: Vec3| (p.x - apex.x).hypot(p.z - apex.z);
    flat(apex) == flat(old) || turned > 0.0 || (turned == 0.0 && far(new) < far(old))
}

fn flat(p: Vec3) -> (f32, f32) {
    (p.x, p.z)
}

/// The edges of a polygon, corner to corner.
fn edges(corners: &[Vec3]) -> impl Iterator<Item = (Vec3, Vec3)> + '_ {
    corners
        .iter()
        .copied()
        .zip(corners.iter().copied().cycle().skip(1))
}

impl Polygon {
    fn nearest(&self, p: Vec3) -> Vec3 {
        let Some((&first, rest)) = self.corners.split_first() else {
            return p;
        };
        rest.windows(2)
            .filter_map(|w| Some(on_triangle(p, first, *w.first()?, *w.get(1)?)))
            .min_by(|x, y| {
                (*x - p)
                    .length_squared()
                    .total_cmp(&(*y - p).length_squared())
            })
            .unwrap_or(first)
    }

    /// Whether its corners turn towards z from x, as seen from above.
    fn turns(&self) -> bool {
        let Some(&first) = self.corners.first() else {
            return true;
        };
        self.corners
            .windows(2)
            .filter_map(|w| Some(turn(first, *w.first()?, *w.get(1)?)))
            .sum::<f32>()
            >= 0.0
    }
}

/// An edge no polygon of its own area is behind.
#[derive(Clone, Copy)]
struct Open {
    polygon: usize,
    area: usize,
    a: Vec3,
    b: Vec3,
}

/// The stretch where two edges that run in opposite directions lie side by side: its ends, halfway
/// between both edges. `None` when they are further than `margin` or do not overlap.
fn beside(e: &Open, o: &Open, margin: f32) -> Option<(Vec3, Vec3)> {
    let along = e.b - e.a;
    let long = along.length_squared();
    if long <= 0.0 {
        return None;
    }
    let place = |p: Vec3| (p - e.a).dot(along) / long;
    let (first, last) = (place(o.b), place(o.a));
    if last - first <= f32::EPSILON || last <= 0.0 || first >= 1.0 {
        return None;
    }
    // The point of the other edge beside a place along this one.
    let across = |t: f32| o.b + (o.a - o.b) * ((t - first) / (last - first));
    let end = |t: f32| {
        let (mine, theirs) = (e.a + along * t, across(t));
        ((mine - theirs).length() <= margin).then(|| (mine + theirs) / 2.0)
    };
    Some((end(first.max(0.0))?, end(last.min(1.0))?))
}

impl Map {
    /// Joins `areas` by their shared edges, by the open ones that are close and by `links`.
    /// Polygons that are not made of real corners and links that reach no polygon are left out.
    pub fn new(areas: &[Area], links: &[Link], margins: Margins) -> Map {
        let mut map = Map::default();
        let mut shared: HashMap<[[u32; 3]; 2], Vec<(usize, usize)>> = HashMap::new();
        for (n, area) in areas.iter().enumerate() {
            map.areas
                .push(Rules::new(area.layers, area.enter_cost, area.travel_cost));
            for polygon in &area.polygons {
                if map.polygons.len() >= MAX_POLYGONS || polygon.len() > MAX_CORNERS {
                    continue;
                }
                let corners: Option<Vec<Vec3>> = polygon
                    .iter()
                    .map(|&i| area.vertices.get(i).copied().filter(|v| v.is_finite()))
                    .collect();
                let Some(mut corners) = corners.filter(|c| c.len() >= 3) else {
                    continue;
                };
                let mut made = Polygon {
                    corners: Vec::new(),
                    area: n,
                    doors: Vec::new(),
                };
                std::mem::swap(&mut made.corners, &mut corners);
                if !made.turns() {
                    made.corners.reverse();
                }
                let at = map.polygons.len();
                for (e, (a, b)) in edges(&made.corners).enumerate() {
                    // Adding nothing makes the two zeros one.
                    let bits = |p: Vec3| [p.x, p.y, p.z].map(|c| (c + 0.0).to_bits());
                    let mut key = [bits(a), bits(b)];
                    key.sort_unstable();
                    shared.entry(key).or_default().push((at, e));
                }
                map.polygons.push(made);
            }
        }
        let mut open = Vec::new();
        for sides in shared.values() {
            let edge = |&(p, e): &(usize, usize)| {
                let polygon = map.polygons.get(p)?;
                let (a, b) = edges(&polygon.corners).nth(e)?;
                Some(Open {
                    polygon: p,
                    area: polygon.area,
                    a,
                    b,
                })
            };
            match (sides.first().and_then(edge), sides.get(1).and_then(edge)) {
                (Some(one), Some(two)) if one.polygon != two.polygon => {
                    map.join(one.polygon, two.polygon, one.a, one.b);
                }
                (Some(one), _) => {
                    let joins = areas.get(one.area).is_some_and(|a| a.joins);
                    open.extend(joins.then_some(one));
                }
                _ => {}
            }
        }
        map.join_open(&mut open, positive(margins.edges));
        map.walkable = map.polygons.len();
        for link in links {
            map.link(link, positive(margins.links));
        }
        // The table above has no order of its own: the same scene has to give the same ways.
        for polygon in &mut map.polygons {
            polygon.doors.sort_by_key(|d| d.to);
        }
        map
    }

    /// Lets `one` and `two` be walked across the edge from `a` to `b`, in the order `one` has it.
    fn join(&mut self, one: usize, two: usize, a: Vec3, b: Vec3) {
        for (from, to, left, right) in [(one, two, b, a), (two, one, a, b)] {
            if let Some(polygon) = self.polygons.get_mut(from) {
                polygon.doors.push(Door { to, left, right });
            }
        }
    }

    fn link(&mut self, link: &Link, reach: f32) {
        if !link.start.is_finite()
            || !link.end.is_finite()
            || self.polygons.len() >= 2 * MAX_POLYGONS
        {
            return;
        }
        let land = |p: Vec3| {
            self.nearest(p, u32::MAX)
                .filter(|(_, q)| (*q - p).length() <= reach)
        };
        let (Some((first, start)), Some((last, end))) = (land(link.start), land(link.end)) else {
            return;
        };
        let at = self.polygons.len();
        self.polygons.push(Polygon {
            corners: vec![start, end],
            area: self.areas.len(),
            doors: Vec::new(),
        });
        self.areas
            .push(Rules::new(link.layers, link.enter_cost, link.travel_cost));
        let mut step = |from: usize, to: usize, p: Vec3| {
            if let Some(polygon) = self.polygons.get_mut(from) {
                polygon.doors.push(Door {
                    to,
                    left: p,
                    right: p,
                });
            }
        };
        step(first, at, start);
        step(at, last, end);
        if link.both_ways {
            step(last, at, end);
            step(at, first, start);
        }
    }

    fn join_open(&mut self, open: &mut [Open], margin: f32) {
        let start = |e: &Open| e.a.x.min(e.b.x);
        open.sort_by(|x, y| {
            start(x)
                .total_cmp(&start(y))
                .then(x.polygon.cmp(&y.polygon))
                .then(x.a.z.total_cmp(&y.a.z))
        });
        for (i, e) in open.iter().enumerate() {
            let end = e.a.x.max(e.b.x) + margin;
            let mut joined = 0;
            for o in open.iter().skip(i + 1) {
                if start(o) > end || joined >= MAX_JOINS {
                    break;
                }
                if o.area == e.area {
                    continue;
                }
                if let Some((a, b)) = beside(e, o, margin) {
                    self.join(e.polygon, o.polygon, a, b);
                    joined += 1;
                }
            }
        }
    }

    /// Whether there is nothing to walk on.
    pub fn is_empty(&self) -> bool {
        self.walkable == 0
    }

    /// How many polygons can be walked on.
    pub fn len(&self) -> usize {
        self.walkable
    }

    fn rules(&self, polygon: &Polygon) -> Rules {
        self.areas.get(polygon.area).copied().unwrap_or(Rules {
            layers: 0,
            enter_cost: 0.0,
            travel_cost: 1.0,
        })
    }

    fn nearest(&self, p: Vec3, layers: u32) -> Option<(usize, Vec3)> {
        self.polygons
            .iter()
            .take(self.walkable)
            .enumerate()
            .filter(|(_, polygon)| self.rules(polygon).layers & layers != 0)
            .map(|(i, polygon)| {
                let q = polygon.nearest(p);
                (i, q, (q - p).length_squared())
            })
            .min_by(|x, y| x.2.total_cmp(&y.2))
            .map(|(i, q, _)| (i, q))
    }

    /// The point of the map nearest to `p`, among the areas on `layers`.
    pub fn closest(&self, p: Vec3, layers: u32) -> Option<Vec3> {
        self.nearest(p, layers).map(|(_, q)| q)
    }

    /// The best way from `from` to `to`, both first moved onto the map, over the areas on
    /// `layers`. When `to` cannot be reached the way ends at the nearest point that can. Empty when
    /// there is nothing to walk on.
    pub fn way(&self, from: Vec3, to: Vec3, layers: u32, shape: Shape) -> Vec<Vec3> {
        if !from.is_finite() || !to.is_finite() {
            return Vec::new();
        }
        let (Some((first, start)), Some((last, end))) =
            (self.nearest(from, layers), self.nearest(to, layers))
        else {
            return Vec::new();
        };
        let mut search = self.search(first, start, last, end, layers);
        let mut goal = (last, end);
        if !search.contains_key(&last) {
            // Everything that can be reached was looked at.
            let best = search
                .keys()
                .filter(|i| **i < self.walkable)
                .filter_map(|&i| {
                    let q = self.polygons.get(i)?.nearest(to);
                    Some((i, q, (q - to).length_squared()))
                })
                .min_by(|x, y| x.2.total_cmp(&y.2).then(x.0.cmp(&y.0)));
            let Some((i, q, _)) = best else {
                return Vec::new();
            };
            goal = (i, q);
            search = self.search(first, start, i, q, layers);
        }
        let mut doors = Vec::new();
        let mut entries = Vec::new();
        let mut at = goal.0;
        while let Some(Step {
            came: Some((before, door)),
            entry,
            ..
        }) = search.get(&at)
        {
            doors.push(*door);
            entries.push(*entry);
            at = *before;
            if doors.len() > self.polygons.len() {
                return Vec::new();
            }
        }
        doors.reverse();
        entries.reverse();
        let inner: Vec<Vec3> = match shape {
            Shape::Corners => {
                // A link is taken by its ends, so the string is pulled between them.
                let mut out = vec![start];
                let mut rest = doors.as_slice();
                while let Some(i) = rest.iter().position(|d| d.left == d.right) {
                    let (before, after) = rest.split_at(i);
                    if let Some((point, after)) = after.split_first() {
                        tight(&mut out, point.left, before);
                        rest = after;
                    }
                }
                tight(&mut out, goal.1, rest);
                return out;
            }
            Shape::Middles => doors.iter().map(|d| (d.left + d.right) / 2.0).collect(),
            Shape::Raw => entries,
        };
        [start].into_iter().chain(inner).chain([goal.1]).collect()
    }

    /// A* from the polygon `first` to `last`. Every polygon that was reached is in the answer.
    fn search(
        &self,
        first: usize,
        start: Vec3,
        last: usize,
        end: Vec3,
        layers: u32,
    ) -> HashMap<usize, Step> {
        // Never more than what is left really costs, or the way found would not be the best.
        let cheapest = self
            .areas
            .iter()
            .filter(|a| a.layers & layers != 0)
            .map(|a| a.travel_cost)
            .fold(f32::MAX, f32::min);
        let mut steps = HashMap::new();
        steps.insert(
            first,
            Step {
                cost: 0.0,
                entry: start,
                came: None,
                done: false,
            },
        );
        let mut queue = BinaryHeap::from([Reverse((0u32, first))]);
        while let Some(Reverse((_, at))) = queue.pop() {
            let Some(step) = steps.get_mut(&at).filter(|s| !s.done) else {
                continue;
            };
            step.done = true;
            if at == last {
                break;
            }
            let (cost, entry) = (step.cost, step.entry);
            let Some(polygon) = self.polygons.get(at) else {
                continue;
            };
            let here = self.rules(polygon);
            for door in &polygon.doors {
                let Some(next) = self.polygons.get(door.to) else {
                    continue;
                };
                let there = self.rules(next);
                if there.layers & layers == 0 {
                    continue;
                }
                let into = on_segment(entry, door.left, door.right);
                let mut cost = cost + (into - entry).length() * here.travel_cost;
                if next.area != polygon.area {
                    cost += there.enter_cost;
                }
                if steps
                    .get(&door.to)
                    .is_some_and(|s| s.done || s.cost <= cost)
                {
                    continue;
                }
                steps.insert(
                    door.to,
                    Step {
                        cost,
                        entry: into,
                        came: Some((at, *door)),
                        done: false,
                    },
                );
                let guess = cost + (end - into).length() * cheapest;
                queue.push(Reverse((guess.to_bits(), door.to)));
            }
        }
        steps
    }
}

struct Step {
    cost: f32,
    entry: Vec3,
    came: Option<(usize, Door)>,
    done: bool,
}

/// Goes on with `out` to `end` through `doors` as straight as they let it, with a point wherever the
/// way turns or changes slope.
fn tight(out: &mut Vec<Vec3>, end: Vec3, doors: &[Door]) {
    let start = out.last().copied().unwrap_or(end);
    let last = Door {
        to: 0,
        left: end,
        right: end,
    };
    let door = |i: usize| doors.get(i).copied().unwrap_or(last);
    // The corner the string hangs from and the first door past it.
    let (mut apex, mut from) = (start, 0);
    loop {
        // Doors hung on the corner itself hold nothing back.
        while doors
            .get(from)
            .is_some_and(|d| flat(d.left) == flat(apex) || flat(d.right) == flat(apex))
        {
            from += 1;
        }
        let (mut left, mut right) = (door(from).left, door(from).right);
        let (mut at_left, mut at_right) = (from, from);
        let mut corner = None;
        for i in from + 1..=doors.len() {
            let next = door(i);
            if inward(apex, right, next.right, 1.0) {
                if flat(apex) != flat(left) && side(apex, left, next.right) > 0.0 {
                    corner = Some((left, at_left));
                    break;
                }
                (right, at_right) = (next.right, i);
            }
            if inward(apex, left, next.left, -1.0) {
                if flat(apex) != flat(right) && side(apex, right, next.left) < 0.0 {
                    corner = Some((right, at_right));
                    break;
                }
                (left, at_left) = (next.left, i);
            }
        }
        let (to, reached) = corner.unwrap_or((end, doors.len()));
        climb(out, to, doors.get(from..reached).unwrap_or_default());
        if corner.is_none() {
            return;
        }
        apex = to;
        from = reached + 1;
    }
}

/// Goes on to `to` in a straight line seen from above, with a point on each of `doors` where the
/// ground bends.
fn climb(out: &mut Vec<Vec3>, to: Vec3, doors: &[Door]) {
    let from = out.last().copied().unwrap_or(to);
    let mut leg = vec![from];
    for door in doors {
        let (a, b) = (turn(from, to, door.left), turn(from, to, door.right));
        let t = if (a - b).abs() > f32::EPSILON {
            (a / (a - b)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        leg.push(door.left.lerp(door.right, t));
    }
    leg.push(to);
    let mut kept = from;
    for w in leg.windows(3) {
        let (Some(&p), Some(&next)) = (w.get(1), w.get(2)) else {
            continue;
        };
        if (p - on_segment(p, kept, next)).length() > STRAIGHT {
            out.push(p);
            kept = p;
        }
    }
    if (to - kept).length() > STRAIGHT || out.len() == 1 {
        out.push(to);
    }
}

/// How long a way is.
pub fn length(way: &[Vec3]) -> f32 {
    way.windows(2)
        .filter_map(|w| Some((*w.get(1)? - *w.first()?).length()))
        .sum()
}

/// How far `p` is from the line from `a` to `b`.
pub(crate) fn off_line(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    (p - on_segment(p, a, b)).length()
}
