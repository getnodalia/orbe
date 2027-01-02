// SPDX-License-Identifier: MIT
//! The small steps a paint is made of. Each gives one value, which later steps read by its place.

/// The place of a step.
pub(crate) type Reg = u16;

/// What a value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Yes or no.
    Flag,
    /// This many numbers, from 1 to 4.
    Numbers(u8),
}

pub(crate) const NUMBER: Kind = Kind::Numbers(1);
pub(crate) const THREE: Kind = Kind::Numbers(3);

/// What a paint is told of the point it is drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Input {
    Uv,
    Time,
    Place,
    World,
    Origin,
    Pixel,
    Normal,
    View,
    Color,
    Alpha,
    Metallic,
    Roughness,
    Glow,
    Screen,
    ScreenSize,
    Away,
}

impl Input {
    /// Those a paint reads by name. The others are what an output is before it is set.
    pub(crate) const NAMED: [(&'static str, Input); 10] = [
        ("uv", Input::Uv),
        ("time", Input::Time),
        ("place", Input::Place),
        ("world", Input::World),
        ("origin", Input::Origin),
        ("pixel", Input::Pixel),
        ("view", Input::View),
        ("screen", Input::Screen),
        ("screen_size", Input::ScreenSize),
        ("away", Input::Away),
    ];

    pub(crate) fn kind(self) -> Kind {
        match self {
            Input::Uv | Input::Pixel | Input::Screen | Input::ScreenSize => Kind::Numbers(2),
            Input::Time | Input::Alpha | Input::Metallic | Input::Roughness | Input::Away => NUMBER,
            _ => THREE,
        }
    }

    /// Whether it is known where a point is moved, before anything is drawn.
    pub(crate) fn early(self) -> bool {
        matches!(
            self,
            Input::Uv | Input::Time | Input::Place | Input::World | Input::Origin | Input::Normal
        )
    }
}

/// What a paint sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// How far the point goes, in the world.
    Move,
    /// The colour of the surface, as light.
    Color,
    /// How much of the surface there is.
    Alpha,
    /// How much of a metal it is.
    Metallic,
    /// How rough it is.
    Roughness,
    /// The light it gives off.
    Glow,
    /// Which way it faces, in the world.
    Normal,
}

impl Output {
    /// Every output.
    pub const ALL: [Output; 7] = [
        Output::Move,
        Output::Color,
        Output::Alpha,
        Output::Metallic,
        Output::Roughness,
        Output::Glow,
        Output::Normal,
    ];

    /// Those that say how the surface looks.
    pub(crate) const LOOK: &'static [Output] = &[
        Output::Color,
        Output::Alpha,
        Output::Metallic,
        Output::Roughness,
        Output::Glow,
        Output::Normal,
    ];

    /// Its name in a paint.
    pub fn name(self) -> &'static str {
        match self {
            Output::Move => "move",
            Output::Color => "color",
            Output::Alpha => "alpha",
            Output::Metallic => "metallic",
            Output::Roughness => "roughness",
            Output::Glow => "glow",
            Output::Normal => "normal",
        }
    }

    /// What it is, in a few words.
    pub fn about(self) -> &'static str {
        match self {
            Output::Move => "How far the surface goes from its place",
            Output::Color => "Its colour",
            Output::Alpha => "How much of it there is, from 0 to 1",
            Output::Metallic => "How much of a metal it is, from 0 to 1",
            Output::Roughness => "How rough it is, from 0 to 1",
            Output::Glow => "The light it gives off",
            Output::Normal => "The way it faces",
        }
    }

    pub(crate) fn named(name: &str) -> Option<Output> {
        Output::ALL.into_iter().find(|o| o.name() == name)
    }

    pub(crate) fn kind(self) -> Kind {
        match self {
            Output::Alpha | Output::Metallic | Output::Roughness => NUMBER,
            _ => THREE,
        }
    }

    /// What it is until the paint sets it. A point stays where it is.
    pub(crate) fn before(self) -> Option<Input> {
        match self {
            Output::Move => None,
            Output::Color => Some(Input::Color),
            Output::Alpha => Some(Input::Alpha),
            Output::Metallic => Some(Input::Metallic),
            Output::Roughness => Some(Input::Roughness),
            Output::Glow => Some(Input::Glow),
            Output::Normal => Some(Input::Normal),
        }
    }
}

/// From one value, number by number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum One {
    Neg,
    Not,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Abs,
    Sign,
    Floor,
    Ceil,
    Fract,
    Sqrt,
    Exp,
    Log,
}

/// From two values of the same kind, number by number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Two {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Min,
    Max,
    Pow,
    Atan2,
    Less,
    LessEq,
    Equal,
    And,
    Or,
}

/// What a step does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Op {
    Const([f32; 4]),
    Input(Input),
    Param(u8),
    One(One, Reg),
    Two(Two, Reg, Reg),
    /// The second when the first holds, else the third.
    Pick(Reg, Reg, Reg),
    /// A value put together from numbers of others: the step and which of its numbers.
    Gather([(Reg, u8); 4]),
    Dot(Reg, Reg),
    Length(Reg),
    Normalize(Reg),
    Cross(Reg, Reg),
    /// From a point of three numbers.
    Noise(Reg),
    Clouds(Reg),
    Random(Reg),
    /// How far the nearest of the points strewn one in each cell is; of a flat strewing or not.
    Cells(Reg, bool),
    /// A colour from its hue, how strong it is and how bright.
    Hue(Reg),
    /// A picture at a place.
    Picture(u8, Reg),
    /// What is drawn without the paint, at a place.
    Own(Reg),
    /// What is drawn behind, at a place of the screen.
    Behind(Reg),
    /// How far behind the point what is drawn at a place of the screen is.
    Gap(Reg),
}

/// Everything a step reads, at most four others.
pub(crate) fn reads(op: &Op) -> [Option<Reg>; 4] {
    match *op {
        Op::Const(_) | Op::Input(_) | Op::Param(_) => [None; 4],
        Op::One(_, a)
        | Op::Length(a)
        | Op::Normalize(a)
        | Op::Noise(a)
        | Op::Clouds(a)
        | Op::Random(a)
        | Op::Cells(a, _)
        | Op::Hue(a)
        | Op::Own(a)
        | Op::Behind(a)
        | Op::Gap(a)
        | Op::Picture(_, a) => [Some(a), None, None, None],
        Op::Two(_, a, b) | Op::Dot(a, b) | Op::Cross(a, b) => [Some(a), Some(b), None, None],
        Op::Pick(a, b, c) => [Some(a), Some(b), Some(c), None],
        Op::Gather(parts) => parts.map(|(r, _)| Some(r)),
    }
}

/// What a step costs, more or less, beside an addition.
pub(crate) fn cost(op: &Op) -> usize {
    match op {
        Op::Noise(_) => 16,
        Op::Clouds(_) => 64,
        Op::Cells(_, true) => 16,
        Op::Cells(_, false) => 48,
        Op::Picture(..) | Op::Own(_) | Op::Behind(_) | Op::Gap(_) => 8,
        _ => 1,
    }
}

/// One step and what it gives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Step {
    pub(crate) op: Op,
    pub(crate) kind: Kind,
}

/// The steps that `wanted` need, themselves included, in order.
pub(crate) fn needed(steps: &[Step], wanted: impl Iterator<Item = Reg>) -> Vec<Reg> {
    let mut marks = vec![false; steps.len()];
    for r in wanted {
        if let Some(mark) = marks.get_mut(r as usize) {
            *mark = true;
        }
    }
    // A step only reads those before it.
    for (i, step) in steps.iter().enumerate().rev() {
        if marks.get(i) != Some(&true) {
            continue;
        }
        for r in reads(&step.op).into_iter().flatten() {
            if let Some(mark) = marks.get_mut(r as usize) {
                *mark = true;
            }
        }
    }
    let marked = marks.iter().enumerate().filter(|(_, m)| **m);
    marked.map(|(i, _)| i as Reg).collect()
}

/// What a setting of a paint is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamKind {
    /// This many numbers, from 1 to 4.
    Numbers(u8),
    /// A colour, kept as light.
    Color,
}

/// A setting of a paint, which each node can change.
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    /// Its name.
    pub name: String,
    /// What it is.
    pub kind: ParamKind,
    /// What it is when the node says nothing.
    pub value: [f32; 4],
    /// Between which numbers it goes, when the paint says so.
    pub range: Option<(f32, f32)>,
}

/// A picture a paint uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Its name.
    pub name: String,
    /// The file it is in when the node says nothing; empty for a white one.
    pub file: String,
    /// Its bytes are numbers and not colour.
    pub numbers: bool,
}
