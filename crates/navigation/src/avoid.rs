// SPDX-License-Identifier: MIT
//! Keeping things that move from running into each other.
//!
//! This is the optimal reciprocal collision avoidance of van den Berg, Guy, Lin and Manocha: each
//! other thing forbids half of the plane of velocities, and the one chosen is the nearest to the
//! wanted one that no half forbids. Two that avoid each other each take half of the turn.
//!
//! A wall is an edge that does not move and takes no turn: the speed towards its nearest point is
//! held to what can be covered before touching it. What walls forbid is never given up for others.

use orbe_math::Vec2;

/// Most others one mover takes into account.
pub const MAX_NEIGHBOURS: usize = 128;

const EPSILON: f32 = 1e-5;
/// How far the wish is turned, in radians, so that two who meet exactly head on do not both stop
/// in front of each other.
const LEAN: f32 = 0.01;

/// Something that moves, or stands, and may be in the way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mover {
    /// Where it is.
    pub position: Vec2,
    /// How fast it is going.
    pub velocity: Vec2,
    /// How big it is.
    pub radius: f32,
    /// Those of a higher priority do not turn for those of a lower one.
    pub priority: f32,
    /// The layers it is on.
    pub layers: u32,
    /// Whether it turns out of the way of others.
    pub yields: bool,
}

/// An edge of something that stands still. It is in the way of those on the right of the line
/// from `from` to `to`, where an angle grows from the first axis to the second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wall {
    /// Where it starts.
    pub from: Vec2,
    /// Where it ends.
    pub to: Vec2,
    /// The layers it is on.
    pub layers: u32,
}

/// What a mover would like to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wish {
    /// The velocity it would take if nothing were in the way.
    pub velocity: Vec2,
    /// As fast as it can go.
    pub max_speed: f32,
    /// For how long ahead the chosen velocity has to be safe.
    pub horizon: f32,
    /// The same, for walls.
    pub wall_horizon: f32,
    /// How far it looks.
    pub distance: f32,
    /// How many others it takes into account.
    pub neighbours: usize,
    /// The layers it keeps clear of.
    pub mask: u32,
}

/// A line in the plane of velocities: those on its left are allowed.
#[derive(Clone, Copy)]
struct Line {
    point: Vec2,
    direction: Vec2,
}

fn det(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

fn normal(v: Vec2) -> Vec2 {
    let l = v.length();
    if l > EPSILON {
        v * (1.0 / l)
    } else {
        Vec2::new(1.0, 0.0)
    }
}

/// The velocity `me` should take for the next `dt` seconds: as near to what it wishes as it can be
/// without running into any of `others` or `walls`.
pub fn safe_velocity(me: &Mover, wish: &Wish, others: &[Mover], walls: &[Wall], dt: f32) -> Vec2 {
    let speed = if wish.max_speed.is_finite() {
        wish.max_speed.max(0.0)
    } else {
        0.0
    };
    if !wish.velocity.is_finite() || !me.position.is_finite() || !me.velocity.is_finite() {
        return Vec2::ZERO;
    }
    let horizon = if wish.horizon.is_finite() {
        wish.horizon.max(EPSILON)
    } else {
        EPSILON
    };
    let step = if dt.is_finite() {
        dt.max(EPSILON)
    } else {
        EPSILON
    };

    let mut near: Vec<(f32, &Mover)> = others
        .iter()
        .filter(|o| o.position.is_finite() && o.velocity.is_finite() && o.radius.is_finite())
        .filter(|o| o.layers & wish.mask != 0 && o.priority >= me.priority)
        .map(|o| ((o.position - me.position).length(), o))
        .filter(|(d, o)| *d <= wish.distance + o.radius)
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(wish.neighbours.min(MAX_NEIGHBOURS));

    let mut lines = against(me, wish, walls, speed, step);
    let fixed = lines.len();
    lines.extend(near.iter().map(|(_, o)| {
        let share = if o.yields && o.priority <= me.priority {
            0.5
        } else {
            1.0
        };
        forbidden(me, o, horizon, step, share)
    }));

    let wanted = if lines.is_empty() {
        wish.velocity
    } else {
        let v = wish.velocity;
        let (sin, cos) = LEAN.sin_cos();
        Vec2::new(v.x * cos - v.y * sin, v.x * sin + v.y * cos)
    };
    let (failed, mut best) = solve(&lines, speed, wanted, false);
    // When the walls alone cannot all be kept, the nearest ones have been.
    if failed >= fixed && failed < lines.len() {
        best = least_bad(&lines, fixed, failed, speed, best);
    }
    best
}

/// The lines that keep `me` clear of the walls within reach, the nearest first.
fn against(me: &Mover, wish: &Wish, walls: &[Wall], speed: f32, dt: f32) -> Vec<Line> {
    let horizon = if wish.wall_horizon.is_finite() {
        wish.wall_horizon.max(dt)
    } else {
        dt
    };
    let radius = me.radius.max(0.0);
    let mut near: Vec<(f32, Vec2)> = walls
        .iter()
        .filter(|w| w.from.is_finite() && w.to.is_finite() && w.layers & wish.mask != 0)
        .filter_map(|w| {
            let along = w.to - w.from;
            let long = along.dot(along);
            // Only from the side it faces.
            if long <= EPSILON || det(along, me.position - w.from) > 0.0 {
                return None;
            }
            let t = ((me.position - w.from).dot(along) / long).clamp(0.0, 1.0);
            let apart = me.position - (w.from + along * t);
            let gap = apart.length();
            if gap - radius > speed * (horizon + dt) {
                return None;
            }
            let out = if gap > EPSILON {
                apart * (1.0 / gap)
            } else {
                normal(Vec2::new(along.y, -along.x))
            };
            Some((gap, out))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(MAX_NEIGHBOURS);
    near.iter()
        .map(|&(gap, out)| {
            let room = gap - radius;
            // Touching it: get apart within this step, as fast as it can.
            let least = if room > 0.0 {
                -room / horizon
            } else {
                (-room / dt).min(speed)
            };
            Line {
                point: out * least,
                direction: Vec2::new(out.y, -out.x),
            }
        })
        .collect()
}

/// The line that keeps `me` clear of `other`.
fn forbidden(me: &Mover, other: &Mover, horizon: f32, dt: f32, share: f32) -> Line {
    let apart = other.position - me.position;
    let closing = me.velocity - other.velocity;
    let far = apart.dot(apart);
    let together = me.radius.max(0.0) + other.radius.max(0.0);
    let (direction, change) = if far > together * together {
        // From the centre of the circle that cuts off the cone to the closing velocity.
        let w = closing - apart * (1.0 / horizon);
        let ahead = w.dot(apart);
        if ahead < 0.0 && ahead * ahead > together * together * w.dot(w) {
            let out = normal(w);
            (
                Vec2::new(out.y, -out.x),
                out * (together / horizon - w.length()),
            )
        } else {
            let leg = (far - together * together).max(0.0).sqrt();
            let direction = if det(apart, w) > 0.0 {
                Vec2::new(
                    apart.x * leg - apart.y * together,
                    apart.x * together + apart.y * leg,
                ) * (1.0 / far)
            } else {
                Vec2::new(
                    apart.x * leg + apart.y * together,
                    -apart.x * together + apart.y * leg,
                ) * (-1.0 / far)
            };
            (direction, direction * closing.dot(direction) - closing)
        }
    } else {
        // Already overlapping: get apart within this step.
        let w = closing - apart * (1.0 / dt);
        let out = normal(w);
        (Vec2::new(out.y, -out.x), out * (together / dt - w.length()))
    };
    Line {
        point: me.velocity + change * share,
        direction,
    }
}

/// The best point of line `i` inside the circle of radius `speed` that the lines before it allow.
fn on_line(lines: &[Line], i: usize, speed: f32, wanted: Vec2, outward: bool) -> Option<Vec2> {
    let line = lines.get(i)?;
    let along = line.point.dot(line.direction);
    let room = along * along + speed * speed - line.point.dot(line.point);
    if room < 0.0 {
        return None;
    }
    let half = room.sqrt();
    let (mut low, mut high) = (-along - half, -along + half);
    for other in lines.iter().take(i) {
        let below = det(line.direction, other.direction);
        let above = det(other.direction, line.point - other.point);
        if below.abs() <= EPSILON {
            if above < 0.0 {
                return None;
            }
            continue;
        }
        let t = above / below;
        if below >= 0.0 {
            high = high.min(t);
        } else {
            low = low.max(t);
        }
        if low > high {
            return None;
        }
    }
    let t = if outward {
        if wanted.dot(line.direction) > 0.0 {
            high
        } else {
            low
        }
    } else {
        line.direction.dot(wanted - line.point).clamp(low, high)
    };
    Some(line.point + line.direction * t)
}

/// The allowed velocity nearest to `wanted`, or furthest along it when `outward`. Also returns the
/// first line that could not be kept, `lines.len()` when all were.
fn solve(lines: &[Line], speed: f32, wanted: Vec2, outward: bool) -> (usize, Vec2) {
    let mut result = if outward {
        wanted * speed
    } else if wanted.length() > speed {
        normal(wanted) * speed
    } else {
        wanted
    };
    for (i, line) in lines.iter().enumerate() {
        if det(line.direction, line.point - result) > 0.0 {
            match on_line(lines, i, speed, wanted, outward) {
                Some(better) => result = better,
                None => return (i, result),
            }
        }
    }
    (lines.len(), result)
}

/// When no velocity keeps every line, the one that breaks them by the least. The first `fixed`
/// lines are kept whatever happens.
fn least_bad(lines: &[Line], fixed: usize, first: usize, speed: f32, mut result: Vec2) -> Vec2 {
    let mut worst = 0.0;
    for (i, line) in lines.iter().enumerate().skip(first) {
        if det(line.direction, line.point - result) <= worst {
            continue;
        }
        let between = lines.iter().take(i).skip(fixed).filter_map(|other| {
            let cross = det(line.direction, other.direction);
            let point = if cross.abs() <= EPSILON {
                if line.direction.dot(other.direction) > 0.0 {
                    return None;
                }
                (line.point + other.point) * 0.5
            } else {
                let t = det(other.direction, line.point - other.point) / cross;
                line.point + line.direction * t
            };
            Some(Line {
                point,
                direction: normal(other.direction - line.direction),
            })
        });
        let balanced: Vec<Line> = lines.iter().take(fixed).copied().chain(between).collect();
        let into = Vec2::new(-line.direction.y, line.direction.x);
        let (failed, better) = solve(&balanced, speed, into, true);
        if failed >= balanced.len() {
            result = better;
        }
        worst = det(line.direction, line.point - result);
    }
    result
}
