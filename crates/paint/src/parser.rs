// SPDX-License-Identifier: MIT
//! Reads a paint into its steps.

use crate::lexer::{lex, Tok, Token};
use crate::run::{run_step, srgb_to_light, Spot};
use crate::steps::{
    cost, needed, reads, Input, Kind, One, Op, Output, Param, ParamKind, Picture, Reg, Step, Two,
    NUMBER, THREE,
};
use crate::{PaintError, MAX_PARAMS, MAX_PICTURES, MAX_SOURCE};
use std::collections::BTreeMap;

/// Most steps in a paint.
const MAX_STEPS: usize = 1024;
/// Most that all its steps may cost.
const MAX_COST: usize = 2048;
/// How deep brackets and calls may go.
const MAX_DEPTH: u32 = 64;

pub(crate) struct Read {
    pub(crate) steps: Vec<Step>,
    pub(crate) outputs: [Option<Reg>; Output::ALL.len()],
    pub(crate) params: Vec<Param>,
    pub(crate) pictures: Vec<Picture>,
}

type Result<T> = std::result::Result<T, PaintError>;

pub(crate) fn parse(source: &str) -> Result<Read> {
    if source.len() > MAX_SOURCE {
        return Err(PaintError::new(0, "the paint is too long", ""));
    }
    let mut p = Parser {
        tokens: lex(source)?,
        at: 0,
        depth: 0,
        spent: 0,
        names: BTreeMap::new(),
        read: Read {
            steps: Vec::new(),
            outputs: [None; Output::ALL.len()],
            params: Vec::new(),
            pictures: Vec::new(),
        },
    };
    p.header()?;
    while p.at < p.tokens.len() {
        if p.eat_end() {
            continue;
        }
        p.statement()?;
        if !p.eat_end() {
            return Err(p.unexpected());
        }
    }
    p.check_move()?;
    Ok(p.read)
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    depth: u32,
    spent: usize,
    /// What `let` has named.
    names: BTreeMap<String, Reg>,
    read: Read,
}

/// The words a paint cannot give another meaning to.
fn taken(name: &str) -> bool {
    matches!(
        name,
        "let" | "param" | "picture" | "from" | "to" | "as" | "and" | "or" | "not" | "pi"
    ) || Output::named(name).is_some()
        || Input::NAMED.iter().any(|(n, _)| *n == name)
        || function(name)
}

/// Every function, for its name alone.
fn function(name: &str) -> bool {
    crate::card::FUNCTIONS
        .iter()
        .any(|(signature, _)| signature.split('(').next() == Some(name))
}

impl Parser {
    fn line(&self) -> u32 {
        let last = self.tokens.last();
        self.tokens.get(self.at).or(last).map_or(0, |t| t.line)
    }

    fn fail<T>(&self, message: &'static str, about: impl Into<String>) -> Result<T> {
        Err(PaintError::new(self.line(), message, about))
    }

    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.at).map(|t| &t.tok)
    }

    fn is_sign(&self, sign: &str) -> bool {
        matches!(self.peek(), Some(Tok::Sign(s)) if *s == sign)
    }

    fn eat_sign(&mut self, sign: &str) -> bool {
        let found = self.is_sign(sign);
        self.at += usize::from(found);
        found
    }

    fn eat_word(&mut self, word: &str) -> bool {
        let found = matches!(self.peek(), Some(Tok::Name(n)) if n == word);
        self.at += usize::from(found);
        found
    }

    fn eat_end(&mut self) -> bool {
        let found = self.peek() == Some(&Tok::End);
        self.at += usize::from(found);
        found
    }

    fn unexpected(&self) -> PaintError {
        let about = match self.peek() {
            Some(Tok::Name(n)) => n.clone(),
            Some(Tok::Number(n)) => n.to_string(),
            Some(Tok::Text(t)) => t.clone(),
            Some(Tok::Sign(s)) => (*s).to_string(),
            Some(Tok::End) | None => {
                return PaintError::new(self.line(), "the line ends too soon", "")
            }
        };
        PaintError::new(self.line(), "\"{}\" is not expected here", about)
    }

    fn need(&mut self, sign: &'static str) -> Result<()> {
        if self.eat_sign(sign) {
            return Ok(());
        }
        self.fail("a \"{}\" is missing", sign)
    }

    fn name(&mut self) -> Result<String> {
        let Some(Tok::Name(name)) = self.peek() else {
            return Err(self.unexpected());
        };
        let name = name.clone();
        self.at += 1;
        Ok(name)
    }

    /// A name for something new.
    fn new_name(&mut self) -> Result<String> {
        let name = self.name()?;
        let params = self.read.params.iter().map(|p| &p.name);
        let known = params.chain(self.read.pictures.iter().map(|p| &p.name));
        if taken(&name) || known.into_iter().any(|n| *n == name) {
            self.at -= 1;
            return self.fail("\"{}\" already means something else", name);
        }
        Ok(name)
    }

    fn header(&mut self) -> Result<()> {
        while self.eat_end() {}
        if !self.eat_word("orbe_paint") {
            return self.fail("a paint begins with \"{}\"", crate::HEADER);
        }
        match self.peek() {
            Some(Tok::Number(1.0)) => self.at += 1,
            _ => return self.fail("this paint is for a newer version of Orbe", ""),
        }
        if self.eat_end() {
            Ok(())
        } else {
            Err(self.unexpected())
        }
    }

    fn statement(&mut self) -> Result<()> {
        if self.eat_word("param") {
            return self.param();
        }
        if self.eat_word("picture") {
            return self.picture();
        }
        if self.eat_word("let") {
            let name = self.new_name()?;
            self.need("=")?;
            let value = self.expression()?;
            self.names.insert(name, value);
            return Ok(());
        }
        let name = self.name()?;
        let output = Output::named(&name);
        let change = [
            ("+=", Two::Add),
            ("-=", Two::Sub),
            ("*=", Two::Mul),
            ("/=", Two::Div),
        ];
        let change = change.into_iter().find(|(s, _)| self.is_sign(s));
        if change.is_none() && !self.is_sign("=") {
            if output.is_none() && !self.names.contains_key(&name) && !taken(&name) {
                self.at -= 1;
                return self.fail("nothing is called \"{}\"", name);
            }
            return Err(self.unexpected());
        }
        if output.is_none() && !self.names.contains_key(&name) {
            self.at -= 1;
            return if taken(&name) || self.read.params.iter().any(|p| p.name == name) {
                self.fail("\"{}\" cannot be changed here", name)
            } else {
                self.fail("\"{}\" is new: write \"let\" before it", name)
            };
        }
        let before = match change {
            Some(_) => Some(self.value_of(&name)?),
            None => None,
        };
        self.at += 1;
        let mut value = self.expression()?;
        if let (Some((_, how)), Some(before)) = (change, before) {
            value = self.two(how, before, value)?;
        }
        match output {
            Some(output) => {
                let value = self.fit(value, output.kind())?;
                if let Some(place) = self.read.outputs.get_mut(output as usize) {
                    *place = Some(value);
                }
            }
            None => {
                self.names.insert(name, value);
            }
        }
        Ok(())
    }

    /// `param name = value from 0 to 1`
    fn param(&mut self) -> Result<()> {
        let name = self.new_name()?;
        if self.read.params.len() >= MAX_PARAMS {
            return self.fail("a paint has {} settings at most", MAX_PARAMS.to_string());
        }
        self.need("=")?;
        let color = matches!(self.peek(), Some(Tok::Name(n)) if n == "color");
        let (value, kind) = self.constant()?;
        let Kind::Numbers(count) = kind else {
            return self.fail("this needs numbers and not a yes or a no", "");
        };
        let mut range = None;
        if self.eat_word("from") {
            let ends = [self.constant()?, {
                if !self.eat_word("to") {
                    return self.fail("a \"{}\" is missing", "to");
                }
                self.constant()?
            }];
            let [([low, ..], NUMBER), ([high, ..], NUMBER)] = ends else {
                return self.fail("a range goes from less to more", "");
            };
            if low >= high {
                return self.fail("a range goes from less to more", "");
            }
            range = Some((low, high));
        }
        let kind = if color {
            ParamKind::Color
        } else {
            ParamKind::Numbers(count)
        };
        let at = self.read.params.len() as u8;
        self.read.params.push(Param {
            name: name.clone(),
            kind,
            value,
            range,
        });
        let r = self.push(Op::Param(at), Kind::Numbers(count))?;
        self.names.insert(name, r);
        Ok(())
    }

    /// `picture name = "file.png" as numbers`
    fn picture(&mut self) -> Result<()> {
        let name = self.new_name()?;
        if self.names.contains_key(&name) {
            return self.fail("\"{}\" already means something else", name);
        }
        if self.read.pictures.len() >= MAX_PICTURES {
            return self.fail("a paint has {} pictures at most", MAX_PICTURES.to_string());
        }
        let mut file = String::new();
        if self.eat_sign("=") {
            let Some(Tok::Text(text)) = self.peek() else {
                return self.fail("a picture is named between quotes", "");
            };
            file.clone_from(text);
            self.at += 1;
        }
        let numbers = self.eat_word("as");
        if numbers && !self.eat_word("numbers") {
            return Err(self.unexpected());
        }
        self.read.pictures.push(Picture {
            name,
            file,
            numbers,
        });
        Ok(())
    }

    /// An expression that is the same everywhere, worked out.
    fn constant(&mut self) -> Result<([f32; 4], Kind)> {
        let from = self.at;
        let r = self.expression()?;
        let order = needed(&self.read.steps, std::iter::once(r));
        let mut regs = vec![[0.0; 4]; self.read.steps.len()];
        for i in order {
            let Some(step) = self.read.steps.get(i as usize) else {
                continue;
            };
            if matches!(
                step.op,
                Op::Input(_)
                    | Op::Param(_)
                    | Op::Picture(..)
                    | Op::Own(_)
                    | Op::Behind(_)
                    | Op::Gap(_)
            ) {
                self.at = from;
                return self.fail(
                    "a setting begins with a value that is the same everywhere",
                    "",
                );
            }
            let value = run_step(step, &regs, &Spot::default(), &[], &|_, _| [1.0; 4]);
            if let Some(place) = regs.get_mut(i as usize) {
                *place = value;
            }
        }
        let value = regs.get(r as usize).copied().unwrap_or_default();
        Ok((
            value.map(|v| if v.is_finite() { v } else { 0.0 }),
            self.kind(r),
        ))
    }

    // Expressions, from what binds least to what binds most.

    fn expression(&mut self) -> Result<Reg> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self.fail("this goes too deep", "");
        }
        let mut left = self.both()?;
        while self.eat_word("or") || self.eat_sign("||") {
            let right = self.both()?;
            left = self.two(Two::Or, left, right)?;
        }
        self.depth -= 1;
        Ok(left)
    }

    fn both(&mut self) -> Result<Reg> {
        let mut left = self.compared()?;
        while self.eat_word("and") || self.eat_sign("&&") {
            let right = self.compared()?;
            left = self.two(Two::And, left, right)?;
        }
        Ok(left)
    }

    fn compared(&mut self) -> Result<Reg> {
        let mut turned = false;
        while self.eat_word("not") {
            turned = !turned;
        }
        let held = self.comparison()?;
        if turned {
            return self.one(One::Not, held);
        }
        Ok(held)
    }

    fn comparison(&mut self) -> Result<Reg> {
        let left = self.sum()?;
        let Some(Tok::Sign(sign)) = self.peek().cloned() else {
            return Ok(left);
        };
        if !matches!(sign, "<" | ">" | "<=" | ">=" | "==" | "!=") {
            return Ok(left);
        }
        self.at += 1;
        let right = self.sum()?;
        match sign {
            "<" => self.two(Two::Less, left, right),
            ">" => self.two(Two::Less, right, left),
            "<=" => self.two(Two::LessEq, left, right),
            ">=" => self.two(Two::LessEq, right, left),
            "==" => self.two(Two::Equal, left, right),
            _ => {
                let same = self.two(Two::Equal, left, right)?;
                self.one(One::Not, same)
            }
        }
    }

    fn sum(&mut self) -> Result<Reg> {
        let mut left = self.product()?;
        loop {
            let how = if self.eat_sign("+") {
                Two::Add
            } else if self.eat_sign("-") {
                Two::Sub
            } else {
                return Ok(left);
            };
            let right = self.product()?;
            left = self.two(how, left, right)?;
        }
    }

    fn product(&mut self) -> Result<Reg> {
        let mut left = self.signed()?;
        loop {
            let how = if self.eat_sign("*") {
                Two::Mul
            } else if self.eat_sign("/") {
                Two::Div
            } else if self.eat_sign("%") {
                Two::Rem
            } else {
                return Ok(left);
            };
            let right = self.signed()?;
            left = self.two(how, left, right)?;
        }
    }

    fn signed(&mut self) -> Result<Reg> {
        let mut what = Vec::new();
        loop {
            if self.eat_sign("-") {
                what.push(One::Neg);
            } else if self.eat_sign("!") {
                what.push(One::Not);
            } else {
                break;
            }
        }
        let mut value = self.part()?;
        for how in what.into_iter().rev() {
            value = self.one(how, value)?;
        }
        Ok(value)
    }

    /// A value and the numbers picked from it: `world.xz`.
    fn part(&mut self) -> Result<Reg> {
        let mut value = self.plain()?;
        while self.eat_sign(".") {
            let letters = self.name()?;
            let Kind::Numbers(count) = self.kind(value) else {
                self.at -= 1;
                return Err(self.unexpected());
            };
            let mut parts = [(value, 0); 4];
            let picked = letters.len();
            let mut good = (1..=4).contains(&picked);
            for (part, letter) in parts.iter_mut().zip(letters.chars()) {
                let at = "xyzw".find(letter).or_else(|| "rgba".find(letter));
                match at.filter(|at| *at < usize::from(count)) {
                    Some(at) => part.1 = at as u8,
                    None => good = false,
                }
            }
            if !good {
                self.at -= 1;
                return self.fail("there is no \".{}\" in this", letters);
            }
            value = self.push(Op::Gather(parts), Kind::Numbers(picked as u8))?;
        }
        Ok(value)
    }

    fn plain(&mut self) -> Result<Reg> {
        let Some(tok) = self.peek().cloned() else {
            return Err(self.unexpected());
        };
        match tok {
            Tok::Number(n) => {
                self.at += 1;
                self.push(Op::Const([n, 0.0, 0.0, 0.0]), NUMBER)
            }
            Tok::Sign("(") => {
                self.at += 1;
                let value = self.expression()?;
                self.need(")")?;
                Ok(value)
            }
            Tok::Name(name) => {
                self.at += 1;
                if self.eat_sign("(") {
                    return self.call(&name);
                }
                let value = self.value_of(&name);
                if value.is_err() {
                    self.at -= 1;
                }
                value
            }
            _ => Err(self.unexpected()),
        }
    }

    fn value_of(&mut self, name: &str) -> Result<Reg> {
        if let Some(r) = self.names.get(name) {
            return Ok(*r);
        }
        if name == "pi" {
            return self.push(Op::Const([std::f32::consts::PI, 0.0, 0.0, 0.0]), NUMBER);
        }
        if let Some((_, input)) = Input::NAMED.iter().find(|(n, _)| *n == name) {
            return self.push(Op::Input(*input), input.kind());
        }
        if let Some(output) = Output::named(name) {
            let set = self.read.outputs.get(output as usize).copied().flatten();
            return match (set, output.before()) {
                (Some(r), _) => Ok(r),
                (None, Some(input)) => self.push(Op::Input(input), input.kind()),
                (None, None) => self.push(Op::Const([0.0; 4]), output.kind()),
            };
        }
        if self.read.pictures.iter().any(|p| p.name == name) || function(name) {
            return self.fail("\"{}\" is followed by brackets", name);
        }
        self.fail("nothing is called \"{}\"", name)
    }

    fn call(&mut self, name: &str) -> Result<Reg> {
        let line = self.line();
        if name == "color" {
            return self.color();
        }
        let mut args = Vec::new();
        while !self.is_sign(")") {
            args.push(self.expression()?);
            if !self.eat_sign(",") {
                break;
            }
        }
        self.need(")")?;
        let picture = self.read.pictures.iter().position(|p| p.name == name);
        if let Some(i) = picture {
            let [at] = args[..] else {
                return self.wrong_count(line, name);
            };
            let at = self.exactly(at, Kind::Numbers(2), line, name)?;
            return self.push(Op::Picture(i as u8, at), Kind::Numbers(4));
        }
        if !function(name) {
            return Err(PaintError::new(
                line,
                "there is no function called \"{}\"",
                name,
            ));
        }
        match self.built_in(name, &args)? {
            Some(r) => Ok(r),
            None => self.wrong_count(line, name),
        }
    }

    fn wrong_count<T>(&self, line: u32, name: &str) -> Result<T> {
        let message = "\"{}\" is given too many things or too few";
        Err(PaintError::new(line, message, name))
    }

    fn exactly(&self, r: Reg, kind: Kind, line: u32, name: &str) -> Result<Reg> {
        if self.kind(r) == kind {
            return Ok(r);
        }
        let message = "\"{}\" is given something of another kind";
        Err(PaintError::new(line, message, name))
    }

    /// `color("#1a2b3c")`, after its bracket.
    fn color(&mut self) -> Result<Reg> {
        let Some(Tok::Text(text)) = self.peek().cloned() else {
            return self.fail("a colour is written like color(\"{}\")", "#3aa5b8");
        };
        let digits = text.strip_prefix('#').unwrap_or(&text);
        let whole = u32::from_str_radix(digits, 16).ok();
        let (Some(n), 6, true) = (whole, digits.len(), digits.is_ascii()) else {
            return self.fail("a colour is written like color(\"{}\")", "#3aa5b8");
        };
        self.at += 1;
        self.need(")")?;
        let part = |shift: u32| srgb_to_light(((n >> shift) & 255) as f32 / 255.0);
        self.push(Op::Const([part(16), part(8), part(0), 0.0]), THREE)
    }

    /// A function of the language, or nothing when it is given another number of things.
    fn built_in(&mut self, name: &str, args: &[Reg]) -> Result<Option<Reg>> {
        let line = self.line();
        let number = |v: f32| Op::Const([v, 0.0, 0.0, 0.0]);
        let one = match name {
            "sin" => Some(One::Sin),
            "cos" => Some(One::Cos),
            "tan" => Some(One::Tan),
            "asin" => Some(One::Asin),
            "acos" => Some(One::Acos),
            "abs" => Some(One::Abs),
            "sign" => Some(One::Sign),
            "floor" => Some(One::Floor),
            "ceil" => Some(One::Ceil),
            "fract" => Some(One::Fract),
            "sqrt" => Some(One::Sqrt),
            "exp" => Some(One::Exp),
            "log" => Some(One::Log),
            _ => None,
        };
        if let Some(how) = one {
            let &[a] = args else { return Ok(None) };
            return self.one(how, a).map(Some);
        }
        Ok(Some(match (name, args) {
            ("round", &[a]) => {
                let half = self.push(number(0.5), NUMBER)?;
                let up = self.two(Two::Add, a, half)?;
                self.one(One::Floor, up)?
            }
            ("atan", &[a]) => self.one(One::Atan, a)?,
            ("atan", &[a, b]) => self.two(Two::Atan2, a, b)?,
            ("min", &[a, b]) => self.two(Two::Min, a, b)?,
            ("max", &[a, b]) => self.two(Two::Max, a, b)?,
            ("pow", &[a, b]) => self.two(Two::Pow, a, b)?,
            ("step", &[edge, x]) => {
                let (edge, x) = self.alike(edge, x)?;
                let held = self.push(Op::Two(Two::LessEq, edge, x), Kind::Flag)?;
                self.exactly(edge, NUMBER, line, name)?;
                let one = self.push(number(1.0), NUMBER)?;
                let none = self.push(number(0.0), NUMBER)?;
                self.push(Op::Pick(held, one, none), NUMBER)?
            }
            ("clamp", &[x]) => {
                let none = self.push(number(0.0), NUMBER)?;
                let one = self.push(number(1.0), NUMBER)?;
                self.clamp(x, none, one)?
            }
            ("clamp", &[x, low, high]) => self.clamp(x, low, high)?,
            ("mix", &[a, b, t]) => {
                let (a, b) = self.alike(a, b)?;
                let way = self.two(Two::Sub, b, a)?;
                let part = self.two(Two::Mul, way, t)?;
                self.two(Two::Add, a, part)?
            }
            ("smooth", &[from, to, x]) => {
                let whole = self.two(Two::Sub, to, from)?;
                let gone = self.two(Two::Sub, x, from)?;
                let t = self.two(Two::Div, gone, whole)?;
                let none = self.push(number(0.0), NUMBER)?;
                let one = self.push(number(1.0), NUMBER)?;
                let t = self.clamp(t, none, one)?;
                let square = self.two(Two::Mul, t, t)?;
                let (two, three) = (
                    self.push(number(2.0), NUMBER)?,
                    self.push(number(3.0), NUMBER)?,
                );
                let twice = self.two(Two::Mul, two, t)?;
                let left = self.two(Two::Sub, three, twice)?;
                self.two(Two::Mul, square, left)?
            }
            ("pick", &[held, a, b]) => {
                self.exactly(held, Kind::Flag, line, name)?;
                let (a, b) = if self.kind(a) == self.kind(b) {
                    (a, b)
                } else {
                    self.alike(a, b)?
                };
                let kind = self.kind(a);
                self.push(Op::Pick(held, a, b), kind)?
            }
            ("dot", &[a, b]) => {
                let (a, b) = self.alike(a, b)?;
                self.push(Op::Dot(a, b), NUMBER)?
            }
            ("length", &[a]) => {
                self.numbers(a)?;
                self.push(Op::Length(a), NUMBER)?
            }
            ("distance", &[a, b]) => {
                let off = self.two(Two::Sub, a, b)?;
                self.push(Op::Length(off), NUMBER)?
            }
            ("normalize", &[a]) => {
                self.numbers(a)?;
                let kind = self.kind(a);
                self.push(Op::Normalize(a), kind)?
            }
            ("cross", &[a, b]) => {
                self.exactly(a, THREE, line, name)?;
                self.exactly(b, THREE, line, name)?;
                self.push(Op::Cross(a, b), THREE)?
            }
            ("reflect", &[way, normal]) => {
                self.exactly(way, THREE, line, name)?;
                self.exactly(normal, THREE, line, name)?;
                let along = self.push(Op::Dot(way, normal), NUMBER)?;
                let two = self.push(number(2.0), NUMBER)?;
                let twice = self.two(Two::Mul, along, two)?;
                let back = self.two(Two::Mul, normal, twice)?;
                self.two(Two::Sub, way, back)?
            }
            ("drawn", &[at]) => {
                self.exactly(at, Kind::Numbers(2), line, name)?;
                self.push(Op::Own(at), Kind::Numbers(4))?
            }
            ("behind", &[at]) => {
                self.exactly(at, Kind::Numbers(2), line, name)?;
                self.push(Op::Behind(at), THREE)?
            }
            ("gap", &[at]) => {
                self.exactly(at, Kind::Numbers(2), line, name)?;
                self.push(Op::Gap(at), NUMBER)?
            }
            ("turn", &[at, angle]) => {
                self.exactly(at, Kind::Numbers(2), line, name)?;
                self.exactly(angle, NUMBER, line, name)?;
                let (sin, cos) = (self.one(One::Sin, angle)?, self.one(One::Cos, angle)?);
                let less = self.one(One::Neg, sin)?;
                let first = self.push(
                    Op::Gather([(cos, 0), (less, 0), (cos, 0), (cos, 0)]),
                    Kind::Numbers(2),
                )?;
                let second = self.push(
                    Op::Gather([(sin, 0), (cos, 0), (cos, 0), (cos, 0)]),
                    Kind::Numbers(2),
                )?;
                let x = self.push(Op::Dot(first, at), NUMBER)?;
                let y = self.push(Op::Dot(second, at), NUMBER)?;
                self.push(
                    Op::Gather([(x, 0), (y, 0), (y, 0), (y, 0)]),
                    Kind::Numbers(2),
                )?
            }
            ("noise", &[at]) => {
                let at = self.point(at)?;
                self.push(Op::Noise(at), NUMBER)?
            }
            ("clouds", &[at]) => {
                let at = self.point(at)?;
                self.push(Op::Clouds(at), NUMBER)?
            }
            ("random", &[at]) => {
                let at = self.point(at)?;
                self.push(Op::Random(at), NUMBER)?
            }
            ("cells", &[at]) => {
                let flat = self.kind(at) != THREE;
                let at = self.point(at)?;
                self.push(Op::Cells(at, flat), NUMBER)?
            }
            ("hue", &[hue, strength, bright]) => {
                for r in [hue, strength, bright] {
                    self.exactly(r, NUMBER, line, name)?;
                }
                let all = [(hue, 0), (strength, 0), (bright, 0), (bright, 0)];
                let all = self.push(Op::Gather(all), THREE)?;
                self.push(Op::Hue(all), THREE)?
            }
            ("fresnel", &[] | &[_]) => {
                let normal = self.value_of("normal")?;
                let view = self.value_of("view")?;
                let facing = self.push(Op::Dot(normal, view), NUMBER)?;
                let one = self.push(number(1.0), NUMBER)?;
                let none = self.push(number(0.0), NUMBER)?;
                let facing = self.clamp(facing, none, one)?;
                let edge = self.two(Two::Sub, one, facing)?;
                let power = match args {
                    &[power] => self.exactly(power, NUMBER, line, name)?,
                    _ => self.push(number(5.0), NUMBER)?,
                };
                self.two(Two::Pow, edge, power)?
            }
            ("vec2", _) => return self.vector(args, 2),
            ("vec3", _) => return self.vector(args, 3),
            ("vec4", _) => return self.vector(args, 4),
            _ => return Ok(None),
        }))
    }

    fn clamp(&mut self, x: Reg, low: Reg, high: Reg) -> Result<Reg> {
        let x = self.two(Two::Max, x, low)?;
        self.two(Two::Min, x, high)
    }

    /// A vector of `count` numbers from all those of `args`, or from one alone.
    fn vector(&mut self, args: &[Reg], count: u8) -> Result<Option<Reg>> {
        let mut parts = Vec::new();
        for &r in args {
            let Kind::Numbers(n) = self.kind(r) else {
                return self.fail("this needs numbers and not a yes or a no", "");
            };
            parts.extend((0..n).map(|i| (r, i)));
        }
        if let [only] = parts[..] {
            parts = vec![only; usize::from(count)];
        }
        if parts.len() != usize::from(count) {
            return Ok(None);
        }
        let last = parts.last().copied().unwrap_or((0, 0));
        parts.resize(4, last);
        let [a, b, c, d] = parts[..] else {
            return Ok(None);
        };
        let made = self.push(Op::Gather([a, b, c, d]), Kind::Numbers(count))?;
        Ok(Some(made))
    }

    /// A point in space from one, two or three numbers.
    fn point(&mut self, r: Reg) -> Result<Reg> {
        let none = self.push(Op::Const([0.0; 4]), NUMBER)?;
        let parts = match self.kind(r) {
            THREE => return Ok(r),
            NUMBER => [(r, 0), (none, 0), (none, 0), (none, 0)],
            Kind::Numbers(2) => [(r, 0), (r, 1), (none, 0), (none, 0)],
            _ => return self.fail("this takes three numbers", ""),
        };
        self.push(Op::Gather(parts), THREE)
    }

    // Steps.

    fn kind(&self, r: Reg) -> Kind {
        let step = self.read.steps.get(r as usize);
        step.map_or(NUMBER, |s| s.kind)
    }

    fn numbers(&self, r: Reg) -> Result<()> {
        match self.kind(r) {
            Kind::Numbers(_) => Ok(()),
            Kind::Flag => self.fail("this needs numbers and not a yes or a no", ""),
        }
    }

    /// Adds a step, or finds the one that already gives the same.
    fn push(&mut self, op: Op, kind: Kind) -> Result<Reg> {
        let step = Step { op, kind };
        if let Some(i) = self.read.steps.iter().position(|s| *s == step) {
            return Ok(i as Reg);
        }
        debug_assert!(reads(&op)
            .into_iter()
            .flatten()
            .all(|r| usize::from(r) < self.read.steps.len()));
        self.spent += cost(&op);
        if self.read.steps.len() >= MAX_STEPS || self.spent > MAX_COST {
            return self.fail("the paint does too much", "");
        }
        self.read.steps.push(step);
        Ok((self.read.steps.len() - 1) as Reg)
    }

    fn one(&mut self, how: One, a: Reg) -> Result<Reg> {
        let kind = self.kind(a);
        if (how == One::Not) != (kind == Kind::Flag) {
            return match how {
                One::Not => self.fail("this needs a yes or a no and not numbers", ""),
                _ => self.numbers(a).map(|()| a),
            };
        }
        self.push(Op::One(how, a), kind)
    }

    /// Repeats a number until there are as many as in the other.
    fn alike(&mut self, a: Reg, b: Reg) -> Result<(Reg, Reg)> {
        self.numbers(a)?;
        self.numbers(b)?;
        match (self.kind(a), self.kind(b)) {
            (x, y) if x == y => Ok((a, b)),
            (NUMBER, y) => Ok((self.push(Op::Gather([(a, 0); 4]), y)?, b)),
            (x, NUMBER) => Ok((a, self.push(Op::Gather([(b, 0); 4]), x)?)),
            (Kind::Numbers(x), Kind::Numbers(y)) => {
                let both = format!("{x}, {y}");
                self.fail("these have a different count of numbers: {}", both)
            }
            _ => self.fail("this needs numbers and not a yes or a no", ""),
        }
    }

    fn two(&mut self, how: Two, a: Reg, b: Reg) -> Result<Reg> {
        if matches!(how, Two::And | Two::Or) {
            if (self.kind(a), self.kind(b)) != (Kind::Flag, Kind::Flag) {
                return self.fail("this needs a yes or a no and not numbers", "");
            }
            return self.push(Op::Two(how, a, b), Kind::Flag);
        }
        let (a, b) = self.alike(a, b)?;
        let mut kind = self.kind(a);
        if matches!(how, Two::Less | Two::LessEq | Two::Equal) {
            if kind != NUMBER {
                return self.fail("this takes one number", "");
            }
            kind = Kind::Flag;
        }
        self.push(Op::Two(how, a, b), kind)
    }

    /// Brings a value to what an output takes. The fourth number of a picture is left out.
    fn fit(&mut self, r: Reg, kind: Kind) -> Result<Reg> {
        match (self.kind(r), kind) {
            (a, b) if a == b => Ok(r),
            (NUMBER, THREE) => self.push(Op::Gather([(r, 0); 4]), THREE),
            (Kind::Numbers(4), THREE) => {
                self.push(Op::Gather([(r, 0), (r, 1), (r, 2), (r, 2)]), THREE)
            }
            (Kind::Flag, _) => self.fail("this needs numbers and not a yes or a no", ""),
            (_, NUMBER) => self.fail("this takes one number", ""),
            _ => self.fail("this takes three numbers", ""),
        }
    }

    /// Where a point goes is asked before its colour is known.
    fn check_move(&self) -> Result<()> {
        let to = self.read.outputs.first().copied().flatten();
        for r in needed(&self.read.steps, to.into_iter()) {
            let known = match self.read.steps.get(r as usize).map(|s| s.op) {
                Some(Op::Input(input)) => input.early(),
                Some(Op::Own(_) | Op::Behind(_) | Op::Gap(_)) => false,
                _ => true,
            };
            if !known {
                let message = "\"move\" can only use uv, time, place, world, origin and normal";
                return Err(PaintError::new(0, message, ""));
            }
        }
        Ok(())
    }
}
