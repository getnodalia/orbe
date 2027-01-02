// SPDX-License-Identifier: MIT
//! Runs a paint on the processor, one point at a time.

use crate::noise;
use crate::steps::{Input, Kind, One, Op, Output, ParamKind, Reg, Step, Two};
use crate::Paint;

/// Nothing gets bigger than this on its way.
const HUGE: f32 = 1e15;

/// A point of a surface, before its paint.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    /// Where it is in the pictures.
    pub uv: [f32; 2],
    /// Seconds.
    pub time: f32,
    /// Where it is in its mesh.
    pub place: [f32; 3],
    /// Where it is in the world, before it is moved.
    pub world: [f32; 3],
    /// Where its node is in the world.
    pub origin: [f32; 3],
    /// How much of `uv` one pixel of its own picture takes.
    pub pixel: [f32; 2],
    /// Where it is on the screen, from 0 to 1 from the top left.
    pub screen: [f32; 2],
    /// How many pixels the screen has.
    pub screen_size: [f32; 2],
    /// How far from the eye it is.
    pub away: f32,
    /// Which way it faces.
    pub normal: [f32; 3],
    /// Towards the eye.
    pub view: [f32; 3],
    /// How it looks without the paint.
    pub look: Look,
}

/// How a point looks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    /// Its colour, as light.
    pub color: [f32; 3],
    /// How much of it there is.
    pub alpha: f32,
    /// How much of a metal it is.
    pub metallic: f32,
    /// How rough it is.
    pub roughness: f32,
    /// The light it gives off.
    pub glow: [f32; 3],
    /// Which way it faces, in the world and of length one.
    pub normal: [f32; 3],
}

/// What a node has set of its paint.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Values(Vec<[f32; 4]>);

impl Values {
    /// What the paint itself says.
    pub fn of(paint: &Paint) -> Values {
        Values(paint.params().iter().map(|p| p.value).collect())
    }

    /// Changes one, if the paint has it. A colour is given as light.
    pub fn set(&mut self, paint: &Paint, name: &str, value: [f32; 4]) -> bool {
        let at = paint.params().iter().position(|p| p.name == name);
        let Some((at, param)) = at.and_then(|at| Some((at, paint.params().get(at)?))) else {
            return false;
        };
        let count = match param.kind {
            ParamKind::Color => 3,
            ParamKind::Numbers(n) => usize::from(n),
        };
        let Some(place) = self.0.get_mut(at) else {
            return false;
        };
        for (i, (to, from)) in place.iter_mut().zip(value).enumerate() {
            let from = if from.is_finite() { from } else { 0.0 };
            *to = if i < count {
                from.clamp(-HUGE, HUGE)
            } else {
                0.0
            };
        }
        true
    }

    /// In the order of [`Paint::params`].
    pub fn all(&self) -> &[[f32; 4]] {
        &self.0
    }
}

/// Asked for in place of a picture's number, what is drawn without the paint.
pub const OWN: usize = usize::MAX;
/// Asked for in place of a picture's number, what is drawn behind, at a place of the screen.
pub const BEHIND: usize = usize::MAX - 1;
/// Asked for in place of a picture's number, how far behind the point what is drawn at a place of
/// the screen is: the first number, up to [`NOTHING_BEHIND`].
pub const GAP: usize = usize::MAX - 2;
/// How far behind a point nothing is.
pub const NOTHING_BEHIND: f32 = 10_000.0;

/// The colour of a picture at a place, as light, or as it is written when it has numbers.
pub(crate) type Pictures<'a> = &'a dyn Fn(usize, [f32; 2]) -> [f32; 4];

pub(crate) fn srgb_to_light(v: f32) -> f32 {
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn three(v: [f32; 4]) -> [f32; 3] {
    let [x, y, z, _] = v;
    [x, y, z]
}

fn four(v: [f32; 3]) -> [f32; 4] {
    let [x, y, z] = v;
    [x, y, z, 0.0]
}

fn dot(a: [f32; 4], b: [f32; 4]) -> f32 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}

fn unit(v: [f32; 3], or: [f32; 3]) -> [f32; 3] {
    let length = dot(four(v), four(v)).sqrt();
    if length.is_finite() && length > 1e-20 {
        v.map(|v| v / length)
    } else {
        or
    }
}

fn finite(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

fn one(how: One, v: f32) -> f32 {
    match how {
        One::Neg => -v,
        One::Not => f32::from(v == 0.0),
        One::Sin => v.sin(),
        One::Cos => v.cos(),
        One::Tan => v.tan().clamp(-HUGE, HUGE),
        One::Asin => v.clamp(-1.0, 1.0).asin(),
        One::Acos => v.clamp(-1.0, 1.0).acos(),
        One::Atan => v.atan(),
        One::Abs => v.abs(),
        One::Sign if v == 0.0 => 0.0,
        One::Sign => v.signum(),
        One::Floor => v.floor(),
        One::Ceil => v.ceil(),
        One::Fract => v - v.floor(),
        One::Sqrt => v.max(0.0).sqrt(),
        One::Exp => v.min(34.0).exp(),
        One::Log => v.max(1e-30).ln(),
    }
}

fn two(how: Two, a: f32, b: f32) -> f32 {
    let flag = |held: bool| f32::from(held);
    match how {
        Two::Add => (a + b).clamp(-HUGE, HUGE),
        Two::Sub => (a - b).clamp(-HUGE, HUGE),
        Two::Mul => (a * b).clamp(-HUGE, HUGE),
        Two::Div | Two::Rem if b == 0.0 => 0.0,
        Two::Div => (a / b).clamp(-HUGE, HUGE),
        Two::Rem => (a - b * (a / b).floor()).clamp(-HUGE, HUGE),
        Two::Min => a.min(b),
        Two::Max => a.max(b),
        Two::Pow if b == 0.0 => 1.0,
        Two::Pow if a <= 0.0 => 0.0,
        Two::Pow => a.powf(b).min(HUGE),
        Two::Atan2 => a.atan2(b),
        Two::Less => flag(a < b),
        Two::LessEq => flag(a <= b),
        Two::Equal => flag(a == b),
        Two::And => flag(a != 0.0 && b != 0.0),
        Two::Or => flag(a != 0.0 || b != 0.0),
    }
}

/// What a step gives, from what those before it gave.
pub(crate) fn run_step(
    step: &Step,
    regs: &[[f32; 4]],
    spot: &Spot,
    values: &[[f32; 4]],
    pictures: Pictures,
) -> [f32; 4] {
    let reg = |r: Reg| regs.get(r as usize).copied().unwrap_or_default();
    let number = |v: f32| [v, 0.0, 0.0, 0.0];
    let value = match step.op {
        Op::Const(v) => v.map(|v| v.clamp(-HUGE, HUGE)),
        Op::Input(input) => match input {
            Input::Uv => {
                let [u, v] = spot.uv;
                [u, v, 0.0, 0.0]
            }
            Input::Pixel => {
                let [u, v] = spot.pixel;
                [u, v, 0.0, 0.0]
            }
            Input::Screen => {
                let [x, y] = spot.screen;
                [x, y, 0.0, 0.0]
            }
            Input::ScreenSize => {
                let [x, y] = spot.screen_size;
                [x, y, 0.0, 0.0]
            }
            Input::Time => number(spot.time),
            Input::Away => number(spot.away),
            Input::Place => four(spot.place),
            Input::World => four(spot.world),
            Input::Origin => four(spot.origin),
            Input::Normal => four(spot.normal),
            Input::View => four(spot.view),
            Input::Color => four(spot.look.color),
            Input::Alpha => number(spot.look.alpha),
            Input::Metallic => number(spot.look.metallic),
            Input::Roughness => number(spot.look.roughness),
            Input::Glow => four(spot.look.glow),
        },
        Op::Param(i) => values.get(usize::from(i)).copied().unwrap_or_default(),
        Op::One(how, a) => reg(a).map(|v| one(how, v)),
        Op::Two(how, a, b) => {
            let mut out = reg(a);
            for (a, b) in out.iter_mut().zip(reg(b)) {
                *a = two(how, *a, b);
            }
            out
        }
        Op::Pick(held, a, b) => reg(if reg(held)[0] == 0.0 { b } else { a }),
        Op::Gather(parts) => parts.map(|(r, i)| reg(r).get(usize::from(i)).copied().unwrap_or(0.0)),
        Op::Dot(a, b) => number(dot(reg(a), reg(b)).clamp(-HUGE, HUGE)),
        Op::Length(a) => number(dot(reg(a), reg(a)).sqrt().min(HUGE)),
        Op::Normalize(a) => {
            let v = reg(a);
            let length = dot(v, v).sqrt().max(1e-20);
            v.map(|v| v / length)
        }
        Op::Cross(a, b) => {
            let ([ax, ay, az, _], [bx, by, bz, _]) = (reg(a), reg(b));
            four([ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx])
                .map(|v| v.clamp(-HUGE, HUGE))
        }
        Op::Noise(a) => number(noise::noise(three(reg(a)))),
        Op::Clouds(a) => number(noise::clouds(three(reg(a)))),
        Op::Random(a) => number(noise::random(three(reg(a)))),
        Op::Cells(a, flat) => number(noise::cells(three(reg(a)), flat)),
        Op::Hue(a) => {
            let [h, s, v, _] = reg(a);
            let part = |off: f32| {
                let k = (h + off) - (h + off).floor();
                let pure = ((k * 6.0 - 3.0).abs() - 1.0).clamp(0.0, 1.0);
                let seen = v.clamp(0.0, 1.0) * (1.0 + (pure - 1.0) * s.clamp(0.0, 1.0));
                srgb_to_light(seen)
            };
            [part(0.0), part(2.0 / 3.0), part(1.0 / 3.0), 0.0]
        }
        Op::Picture(i, at) => {
            let [u, v, ..] = reg(at);
            pictures(usize::from(i), [finite(u), finite(v)])
        }
        Op::Own(at) => {
            let [u, v, ..] = reg(at);
            pictures(OWN, [finite(u), finite(v)])
        }
        Op::Behind(at) => {
            let [x, y, ..] = reg(at);
            pictures(BEHIND, [finite(x), finite(y)])
        }
        Op::Gap(at) => {
            let [x, y, ..] = reg(at);
            pictures(GAP, [finite(x), finite(y)])
        }
    };
    // What a value does not have counts for nothing in a length.
    let count = match step.kind {
        Kind::Flag => 1,
        Kind::Numbers(n) => usize::from(n),
    };
    let mut value = value;
    for v in value.iter_mut().skip(count) {
        *v = 0.0;
    }
    value
}

impl Paint {
    fn run(
        &self,
        order: &[Reg],
        spot: &Spot,
        values: &Values,
        pictures: Pictures,
    ) -> Vec<[f32; 4]> {
        let mut regs = vec![[0.0; 4]; self.steps.len()];
        for r in order {
            let Some(step) = self.steps.get(*r as usize) else {
                continue;
            };
            let value = run_step(step, &regs, spot, &values.0, pictures);
            if let Some(place) = regs.get_mut(*r as usize) {
                *place = value;
            }
        }
        regs
    }

    /// How far a point is moved, in the world.
    pub fn moved(&self, spot: &Spot, values: &Values, pictures: Pictures) -> [f32; 3] {
        let Some(r) = self.reg(Output::Move) else {
            return [0.0; 3];
        };
        let regs = self.run(&self.moving, spot, values, pictures);
        three(regs.get(r as usize).copied().unwrap_or_default()).map(finite)
    }

    /// How much of the surface there is at a point.
    pub fn alpha(&self, spot: &Spot, values: &Values, pictures: Pictures) -> f32 {
        let Some(r) = self.reg(Output::Alpha) else {
            return spot.look.alpha;
        };
        let regs = self.run(&self.fading, spot, values, pictures);
        let [alpha, ..] = regs.get(r as usize).copied().unwrap_or_default();
        finite(alpha).clamp(0.0, 1.0)
    }

    /// How a point looks.
    pub fn look(&self, spot: &Spot, values: &Values, pictures: Pictures) -> Look {
        let regs = self.run(&self.looking, spot, values, pictures);
        let get = |o: Output| self.reg(o).and_then(|r| regs.get(r as usize)).copied();
        let was = spot.look;
        let number =
            |o: Output, was: f32, low: f32| get(o).map_or(was, |[v, ..]| finite(v).clamp(low, 1.0));
        let light = |o: Output, was: [f32; 3], high: f32| {
            get(o).map_or(was, |v| three(v).map(|v| finite(v).clamp(0.0, high)))
        };
        Look {
            color: light(Output::Color, was.color, 1.0),
            alpha: number(Output::Alpha, was.alpha, 0.0),
            metallic: number(Output::Metallic, was.metallic, 0.0),
            roughness: number(Output::Roughness, was.roughness, 0.04),
            glow: light(Output::Glow, was.glow, 1000.0),
            normal: get(Output::Normal).map_or(was.normal, |v| unit(three(v), was.normal)),
        }
    }
}
