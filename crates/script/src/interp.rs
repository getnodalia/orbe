// SPDX-License-Identifier: MIT
//! The tree-walking interpreter.

use crate::parser::{BinOp, ClassDef, Expr, ExprKind, FnDef, Script, Stmt, StmtKind};
use crate::trace::{Call, Step, Stop};
use crate::ScriptError;
use orbe_core::Variant;
use orbe_math::{Color, Vec2, Vec3};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

type Scope = BTreeMap<String, Variant>;
type Res<T> = Result<T, ScriptError>;

/// Resource bounds for one [`Vm::run`] or [`Vm::call`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Most evaluation steps (statements, expressions and calls).
    pub steps: u64,
    /// Deepest function call nesting.
    pub call_depth: usize,
    /// Longest array, dictionary or string a script may build.
    pub max_len: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            steps: 1_000_000,
            call_depth: 64,
            max_len: 100_000,
        }
    }
}

/// The functions the embedding game offers to scripts.
pub trait Host {
    /// Calls the host function `name`. Returns `None` when the host has no such function, so the
    /// script gets an "unknown function" error; `Some(Err(message))` fails the script.
    fn call(&mut self, name: &str, args: &[Variant]) -> Option<Result<Variant, String>>;

    /// The value of a name the script does not declare, such as a property of what runs it.
    fn property(&mut self, _name: &str) -> Option<Variant> {
        None
    }

    /// Writes the property `name`, which [`Host::property`] gave.
    fn set_property(&mut self, _name: &str, _value: Variant) -> Result<(), String> {
        Ok(())
    }
}

/// A host that offers nothing.
pub struct NoHost;

impl Host for NoHost {
    fn call(&mut self, _name: &str, _args: &[Variant]) -> Option<Result<Variant, String>> {
        None
    }
}

/// The most variables a [`Call`] keeps.
const MAX_STOPPED: usize = 200;
/// The most [`Step`]s a [`Stop`] keeps.
const MAX_STEPS: usize = 200;
/// The most functions under way that a [`Step`] keeps.
const MAX_CALLS: usize = 32;
/// The most of a list or of a text kept of a value seen.
const MAX_SEEN: usize = 64;

/// A value cut to what is worth showing, so that keeping many of them stays cheap.
fn brief(value: &Variant, depth: u32) -> Variant {
    match value {
        Variant::Str(s) => Variant::Str(s.chars().take(MAX_SEEN * 4).collect()),
        Variant::Array(_) if depth >= 2 => Variant::Str("[…]".to_string()),
        Variant::Array(items) => Variant::Array(
            items
                .iter()
                .take(MAX_SEEN)
                .map(|v| brief(v, depth + 1))
                .collect(),
        ),
        Variant::Dict(_) if depth >= 3 => Variant::Str("{…}".to_string()),
        Variant::Dict(items) => Variant::Dict(
            items
                .iter()
                .take(MAX_SEEN)
                .map(|(k, v)| (k.clone(), brief(v, depth + 1)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// A line to stop at: always, or when an expression that may not make sense holds.
type Breakpoint = Option<Res<Expr>>;

/// A script and its global variables.
pub struct Vm {
    /// The lines to stop at as they were given, and what they say.
    asked: BTreeMap<u32, String>,
    breakpoints: BTreeMap<u32, Breakpoint>,
    /// Whether a line that fails is told like one that asks to stop.
    faults: bool,
    stop: Option<Stop>,
    names: BTreeSet<String>,
    lent: BTreeSet<String>,
    functions: BTreeMap<String, Rc<FnDef>>,
    classes: BTreeMap<String, Rc<ClassDef>>,
    body: Vec<Stmt>,
    globals: Scope,
    limits: Limits,
}

impl Vm {
    /// A machine for `script` with the default [`Limits`].
    pub fn new(script: Script) -> Vm {
        Vm::with_limits(script, Limits::default())
    }

    /// A machine for `script` with explicit limits.
    pub fn with_limits(script: Script, limits: Limits) -> Vm {
        Vm {
            functions: script.functions,
            classes: script.classes,
            body: script.body,
            globals: Scope::new(),
            limits,
            asked: BTreeMap::new(),
            breakpoints: BTreeMap::new(),
            faults: false,
            stop: None,
            names: script.names,
            lent: script.lent,
        }
    }

    /// Runs the script's top-level statements; its globals persist for later [`Vm::call`]s.
    pub fn run(&mut self, host: &mut dyn Host) -> Res<()> {
        let body = std::mem::take(&mut self.body);
        let result = self.with_ctx(host, |ctx| ctx.exec_block_in_place(&body).map(|_| ()));
        self.body = body;
        result
    }

    /// Calls the script function `name` with `args`.
    pub fn call(&mut self, name: &str, args: &[Variant], host: &mut dyn Host) -> Res<Variant> {
        self.with_ctx(host, |ctx| ctx.call_user(name, args, 0))
    }

    /// The value of an expression among the script's own variables.
    pub(crate) fn evaluate(&mut self, e: &Expr, host: &mut dyn Host) -> Res<Variant> {
        self.with_ctx(host, |ctx| ctx.eval(e))
    }

    /// The lines to [`Stop`] at, each with the expression that has to hold there or nothing to
    /// stop always; with `faults`, also at one that fails. Replaces those of before.
    pub fn watch(&mut self, lines: &BTreeMap<u32, String>, faults: bool) {
        self.faults = faults;
        if self.asked == *lines {
            return;
        }
        self.asked = lines.clone();
        let read = |when: &String| (!when.trim().is_empty()).then(|| Script::expression(when));
        self.breakpoints = lines.iter().map(|(l, when)| (*l, read(when))).collect();
    }

    /// What was seen from the first line of [`Vm::watch`] reached since the last time.
    pub fn take_stop(&mut self) -> Option<Stop> {
        self.stop.take()
    }

    /// The value of a global variable.
    pub fn global(&self, name: &str) -> Option<&Variant> {
        self.globals.get(name)
    }

    /// Sets a global variable.
    pub fn set_global(&mut self, name: &str, value: Variant) {
        self.globals.insert(name.to_string(), value);
    }

    /// Whether the script defines the function `name`.
    pub fn has_function(&self, name: &str) -> bool {
        self.functions.contains_key(name)
    }

    fn with_ctx<T>(
        &mut self,
        host: &mut dyn Host,
        f: impl FnOnce(&mut Ctx<'_>) -> Res<T>,
    ) -> Res<T> {
        let mut ctx = Ctx {
            functions: &self.functions,
            classes: &self.classes,
            host,
            frames: vec![vec![std::mem::take(&mut self.globals)]],
            under_way: vec![Place::default()],
            steps: 0,
            depth: 0,
            limits: self.limits,
            breakpoints: &self.breakpoints,
            faults: self.faults,
            judging: false,
            stop: &mut self.stop,
            names: &self.names,
            lent: &self.lent,
        };
        let result = f(&mut ctx);
        // Frame 0 is always the globals, whatever happened.
        ctx.frames.truncate(1);
        if let Some(mut frame) = ctx.frames.pop() {
            frame.truncate(1);
            if let Some(g) = frame.pop() {
                self.globals = g;
            }
        }
        result
    }
}

/// The key of an object's dictionary that names its class.
const CLASS_KEY: &str = "class";

/// Most classes one extends in a row.
const MAX_LINEAGE: usize = 16;

enum Flow {
    Normal,
    Break,
    Continue,
    Return(Variant),
}

struct Ctx<'a> {
    functions: &'a BTreeMap<String, Rc<FnDef>>,
    classes: &'a BTreeMap<String, Rc<ClassDef>>,
    host: &'a mut dyn Host,
    /// Frame 0 holds the globals; each call pushes a frame of scopes.
    frames: Vec<Vec<Scope>>,
    /// Where each frame is.
    under_way: Vec<Place>,
    steps: u64,
    /// Rust recursion in progress (statements and expressions), bounded by [`MAX_DEPTH`].
    depth: u32,
    limits: Limits,
    breakpoints: &'a BTreeMap<u32, Breakpoint>,
    faults: bool,
    /// Whether what runs is the condition of a line to stop at.
    judging: bool,
    stop: &'a mut Option<Stop>,
    names: &'a BTreeSet<String>,
    lent: &'a BTreeSet<String>,
}

/// Where a function under way is.
#[derive(Default)]
struct Place {
    name: String,
    line: u32,
    /// Whether another script lends it.
    lent: bool,
}

/// Deepest combined nesting of statements and expressions being evaluated at once; it keeps the
/// interpreter's own stack use bounded however a script nests calls and expressions.
const MAX_DEPTH: u32 = 160;

fn truthy(v: &Variant) -> bool {
    !matches!(v, Variant::Nil | Variant::Bool(false))
}

fn num(v: &Variant) -> Option<f64> {
    match v {
        Variant::Int(i) => Some(*i as f64),
        Variant::Float(f) => Some(*f),
        _ => None,
    }
}

/// The numbers of a number or a vector, and how many components it is of.
fn parts_of(v: &Variant) -> Option<(Vec<f64>, usize)> {
    match v {
        Variant::Vec2(v) => Some((vec![v.x.into(), v.y.into()], 2)),
        Variant::Vec3(v) => Some((vec![v.x.into(), v.y.into(), v.z.into()], 3)),
        Variant::Color(c) => Some((vec![c.r.into(), c.g.into(), c.b.into(), c.a.into()], 4)),
        other => num(other).map(|n| (vec![n], 1)),
    }
}

/// A number, a colour or a vector of `kind` components made of `parts`.
fn of_parts(parts: &[f64], kind: usize, line: u32) -> Res<Variant> {
    if !parts.iter().all(|p| (*p as f32).is_finite()) {
        return finite(f64::NAN, line);
    }
    let part = |i: usize| parts.get(i).copied().unwrap_or_default();
    Ok(match kind {
        2 => Variant::Vec2(Vec2::new(part(0) as f32, part(1) as f32)),
        3 => Variant::Vec3(Vec3::new(part(0) as f32, part(1) as f32, part(2) as f32)),
        4 => Variant::Color(Color::new(
            part(0) as f32,
            part(1) as f32,
            part(2) as f32,
            part(3) as f32,
        )),
        _ => Variant::Float(part(0)),
    })
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn values_equal(a: &Variant, b: &Variant) -> bool {
    match (num(a), num(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}

fn finite(f: f64, line: u32) -> Res<Variant> {
    if f.is_finite() {
        Ok(Variant::Float(f))
    } else {
        Err(ScriptError::new(
            line,
            "arithmetic produced a non-finite number",
        ))
    }
}

impl Ctx<'_> {
    fn step(&mut self, line: u32) -> Res<()> {
        self.steps += 1;
        if self.steps > self.limits.steps {
            Err(ScriptError::new(line, "script ran too long"))
        } else {
            Ok(())
        }
    }

    fn enter(&mut self, line: u32) -> Res<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            self.depth -= 1;
            Err(ScriptError::new(line, "nested too deeply"))
        } else {
            Ok(())
        }
    }

    fn check_len(&self, len: usize, line: u32) -> Res<()> {
        if len > self.limits.max_len {
            Err(ScriptError::new(line, "value is too large"))
        } else {
            Ok(())
        }
    }

    // ---- variables ----

    fn find_mut(&mut self, name: &str) -> Option<&mut Variant> {
        let top = self.frames.len().checked_sub(1)?;
        // The current frame first, then the globals.
        let in_top = self
            .frames
            .get(top)
            .is_some_and(|f| f.iter().any(|s| s.contains_key(name)));
        let frame_index = if in_top { top } else { 0 };
        self.frames
            .get_mut(frame_index)?
            .iter_mut()
            .rev()
            .find_map(|s| s.get_mut(name))
    }

    fn lookup(&mut self, name: &str) -> Option<Variant> {
        match self.find_mut(name) {
            Some(v) => Some(v.clone()),
            None => match name {
                "PI" => Some(Variant::Float(std::f64::consts::PI)),
                "TAU" => Some(Variant::Float(std::f64::consts::TAU)),
                _ => self.host.property(name),
            },
        }
    }

    fn define(&mut self, name: &str, value: Variant) {
        if let Some(scope) = self.frames.last_mut().and_then(|f| f.last_mut()) {
            scope.insert(name.to_string(), value);
        }
    }

    /// The variables of a frame, the innermost first; a name hides the same one further out.
    fn variables(&self, frame: usize) -> Vec<(String, Variant)> {
        let mut names = BTreeSet::new();
        let mut out = Vec::new();
        let scopes = self.frames.get(frame).into_iter().flatten().rev();
        for (name, value) in scopes.flat_map(|s| s.iter()) {
            if out.len() >= MAX_STOPPED {
                break;
            }
            if names.insert(name) {
                out.push((name.clone(), brief(value, 0)));
            }
        }
        out
    }

    /// All that is known here.
    fn seen(&mut self) -> Step {
        let depth = self.under_way.len().saturating_sub(1);
        let kept = (1..=depth).rev().take(MAX_CALLS).chain([0]);
        let calls: Vec<Call> = kept
            .filter_map(|i| {
                let place = self.under_way.get(i)?;
                Some(Call {
                    name: place.name.clone(),
                    line: place.line,
                    own: !place.lent,
                    variables: self.variables(i),
                })
            })
            .collect();
        let known = |name: &str| {
            let of = |c: &Call| c.variables.iter().any(|(n, _)| n == name);
            calls.first().is_some_and(of) || calls.last().is_some_and(of)
        };
        let mut properties = Vec::new();
        for name in self.names.iter().filter(|n| !known(n)).take(MAX_STOPPED) {
            if let Some(value) = self.host.property(name) {
                properties.push((name.clone(), brief(&value, 0)));
            }
        }
        Step {
            calls,
            depth,
            properties,
        }
    }

    /// Keeps what is known at `line`, when it asks to stop or something did before it.
    fn trace(&mut self, line: u32) {
        let mut lent = false;
        if let Some(place) = self.under_way.last_mut() {
            place.line = line;
            lent = place.lent;
        }
        if self.judging {
            return;
        }
        let Some(kept) = self.stop.as_ref().map(|s| s.steps.len()) else {
            if !lent {
                self.reach(line);
            }
            return;
        };
        if kept < MAX_STEPS {
            let step = self.seen();
            if let Some(stop) = self.stop.as_mut() {
                stop.steps.push(step);
            }
        }
    }

    /// Stops at `line` when it asks to and what it says holds, or makes no sense.
    fn reach(&mut self, line: u32) {
        let breakpoints = self.breakpoints;
        let error = match breakpoints.get(&line) {
            None => return,
            Some(None) => None,
            Some(Some(Err(e))) => Some(e.message.clone()),
            Some(Some(Ok(when))) => {
                self.judging = true;
                let holds = self.eval(when);
                self.judging = false;
                match holds {
                    Ok(v) if truthy(&v) => None,
                    Ok(_) => return,
                    Err(e) => Some(e.message),
                }
            }
        };
        let steps = vec![self.seen()];
        *self.stop = Some(Stop { steps, error });
    }

    /// Keeps that the statement under way failed.
    fn fail(&mut self, error: &ScriptError) {
        if !self.faults || self.judging {
            return;
        }
        let last = self.seen();
        match self.stop.as_mut() {
            // The statements around it fail with it.
            Some(stop) if stop.error.is_some() => {}
            Some(stop) => {
                stop.error = Some(error.message.clone());
                if stop.steps.last() != Some(&last) {
                    stop.steps.push(last);
                }
            }
            None => {
                *self.stop = Some(Stop {
                    steps: vec![last],
                    error: Some(error.message.clone()),
                });
            }
        }
    }

    // ---- statements ----

    /// Runs `stmts` in the current innermost scope (the top level and function bodies).
    fn exec_block_in_place(&mut self, stmts: &[Stmt]) -> Res<Flow> {
        for s in stmts {
            match self.exec(s)? {
                Flow::Normal => {}
                other => return Ok(other),
            }
        }
        Ok(Flow::Normal)
    }

    fn exec_block(&mut self, stmts: &[Stmt]) -> Res<Flow> {
        if let Some(f) = self.frames.last_mut() {
            f.push(Scope::new());
        }
        let r = self.exec_block_in_place(stmts);
        if let Some(f) = self.frames.last_mut() {
            f.pop();
        }
        r
    }

    fn exec(&mut self, s: &Stmt) -> Res<Flow> {
        self.enter(s.line)?;
        let r = self.exec_inner(s);
        self.depth -= 1;
        if let Err(e) = &r {
            self.fail(e);
        }
        r
    }

    fn exec_inner(&mut self, s: &Stmt) -> Res<Flow> {
        self.step(s.line)?;
        self.trace(s.line);
        match &s.kind {
            StmtKind::Let(name, e) => {
                let v = self.eval(e)?;
                self.define(name, v);
            }
            StmtKind::Assign {
                name,
                indices,
                op,
                value,
            } => {
                let rhs = self.eval(value)?;
                let mut idx = Vec::with_capacity(indices.len());
                for i in indices {
                    idx.push(self.eval(i)?);
                }
                self.assign(name, &idx, *op, rhs, s.line)?;
            }
            StmtKind::If(arms, otherwise) => {
                for (cond, body) in arms {
                    if truthy(&self.eval(cond)?) {
                        return self.exec_block(body);
                    }
                }
                if let Some(body) = otherwise {
                    return self.exec_block(body);
                }
            }
            StmtKind::While(cond, body) => {
                while truthy(&self.eval(cond)?) {
                    self.step(s.line)?;
                    match self.exec_block(body)? {
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        Flow::Normal | Flow::Continue => {}
                    }
                }
            }
            StmtKind::Match(value, arms, otherwise) => {
                let value = self.eval(value)?;
                for (values, body) in arms {
                    for wanted in values {
                        self.step(s.line)?;
                        if values_equal(&value, &self.eval(wanted)?) {
                            return self.exec_block(body);
                        }
                    }
                }
                if let Some(body) = otherwise {
                    return self.exec_block(body);
                }
            }
            StmtKind::For(name, iter, body) => {
                let items: Vec<Variant> = match self.eval(iter)? {
                    Variant::Array(a) => a,
                    Variant::Dict(d) => d.into_keys().map(Variant::Str).collect(),
                    Variant::Str(t) => t.chars().map(|c| Variant::Str(c.to_string())).collect(),
                    other => {
                        return Err(ScriptError::new(
                            s.line,
                            format!("cannot loop over a {}", other.type_name()),
                        ))
                    }
                };
                for item in items {
                    self.step(s.line)?;
                    if let Some(f) = self.frames.last_mut() {
                        f.push(Scope::new());
                    }
                    self.define(name, item);
                    let r = self.exec_block_in_place(body);
                    if let Some(f) = self.frames.last_mut() {
                        f.pop();
                    }
                    match r? {
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        Flow::Normal | Flow::Continue => {}
                    }
                }
            }
            StmtKind::Return(e) => {
                let v = match e {
                    Some(e) => self.eval(e)?,
                    None => Variant::Nil,
                };
                return Ok(Flow::Return(v));
            }
            StmtKind::Break => return Ok(Flow::Break),
            StmtKind::Continue => return Ok(Flow::Continue),
            StmtKind::Expr(e) => {
                self.eval(e)?;
            }
        }
        Ok(Flow::Normal)
    }

    fn assign(
        &mut self,
        name: &str,
        indices: &[Variant],
        op: Option<BinOp>,
        rhs: Variant,
        line: u32,
    ) -> Res<()> {
        let max_len = self.limits.max_len;
        if let Some(var) = self.find_mut(name) {
            return write(var, indices, op, rhs, line, max_len);
        }
        let Some(mut property) = self.host.property(name) else {
            return Err(ScriptError::new(
                line,
                format!("`{name}` is not defined (use `let`)"),
            ));
        };
        write(&mut property, indices, op, rhs, line, max_len)?;
        self.host
            .set_property(name, property)
            .map_err(|e| ScriptError::new(line, e))
    }

    // ---- expressions ----

    fn eval(&mut self, e: &Expr) -> Res<Variant> {
        self.enter(e.line)?;
        let r = self.eval_inner(e);
        self.depth -= 1;
        r
    }

    fn eval_inner(&mut self, e: &Expr) -> Res<Variant> {
        self.step(e.line)?;
        match &e.kind {
            ExprKind::Lit(v) => Ok(v.clone()),
            ExprKind::Var(name) => self
                .lookup(name)
                .ok_or_else(|| ScriptError::new(e.line, format!("`{name}` is not defined"))),
            ExprKind::Array(items) => {
                self.check_len(items.len(), e.line)?;
                let mut out = Vec::with_capacity(items.len());
                for i in items {
                    out.push(self.eval(i)?);
                }
                Ok(Variant::Array(out))
            }
            ExprKind::Dict(pairs) => {
                self.check_len(pairs.len(), e.line)?;
                let mut out = BTreeMap::new();
                for (k, v) in pairs {
                    let Variant::Str(key) = self.eval(k)? else {
                        return Err(ScriptError::new(e.line, "dictionary keys must be strings"));
                    };
                    out.insert(key, self.eval(v)?);
                }
                Ok(Variant::Dict(out))
            }
            ExprKind::Neg(inner) => match self.eval(inner)? {
                Variant::Int(i) => i
                    .checked_neg()
                    .map(Variant::Int)
                    .ok_or_else(|| ScriptError::new(e.line, "integer overflow")),
                Variant::Float(f) => Ok(Variant::Float(-f)),
                Variant::Vec2(v) => Ok(Variant::Vec2(Vec2::new(-v.x, -v.y))),
                Variant::Vec3(v) => Ok(Variant::Vec3(-v)),
                other => Err(ScriptError::new(
                    e.line,
                    format!("cannot negate a {}", other.type_name()),
                )),
            },
            ExprKind::Not(inner) => Ok(Variant::Bool(!truthy(&self.eval(inner)?))),
            ExprKind::Binary(BinOp::And, a, b) => {
                let left = self.eval(a)?;
                if truthy(&left) {
                    self.eval(b)
                } else {
                    Ok(left)
                }
            }
            ExprKind::Binary(BinOp::Or, a, b) => {
                let left = self.eval(a)?;
                if truthy(&left) {
                    Ok(left)
                } else {
                    self.eval(b)
                }
            }
            ExprKind::Binary(op, a, b) => {
                let (x, y) = (self.eval(a)?, self.eval(b)?);
                binop(*op, x, y, e.line, self.limits.max_len)
            }
            ExprKind::Index(base, index) => {
                let (b, i) = (self.eval(base)?, self.eval(index)?);
                read_index(&b, &i, e.line)
            }
            ExprKind::Call(name, args) => {
                let values = self.values(args)?;
                self.call(name, &values, e.line)
            }
            ExprKind::Method(target, name, args) => self.method(target, name, args, e.line),
        }
    }

    fn values(&mut self, args: &[Expr]) -> Res<Vec<Variant>> {
        let mut values = Vec::with_capacity(args.len());
        for a in args {
            values.push(self.eval(a)?);
        }
        Ok(values)
    }

    fn call(&mut self, name: &str, args: &[Variant], line: u32) -> Res<Variant> {
        if self.functions.contains_key(name) {
            return self.call_user(name, args, line);
        }
        if self.classes.contains_key(name) {
            return self.make(name, args, line);
        }
        if let Some(r) = self.builtin(name, args, line) {
            return r;
        }
        match self.host.call(name, args) {
            Some(Ok(v)) => Ok(v),
            Some(Err(m)) => Err(ScriptError::new(line, m)),
            None => Err(ScriptError::new(line, format!("unknown function `{name}`"))),
        }
    }

    fn call_user(&mut self, name: &str, args: &[Variant], line: u32) -> Res<Variant> {
        let def = self
            .functions
            .get(name)
            .cloned()
            .ok_or_else(|| ScriptError::new(line, format!("unknown function `{name}`")))?;
        self.invoke((name, ""), &def, None, args, line)
            .map(|(v, _)| v)
    }

    /// Runs `def`, by its name and that of its class, with `args`, and with `self` when it is a method, which comes back as it ends.
    fn invoke(
        &mut self,
        (name, class): (&str, &str),
        def: &FnDef,
        this: Option<Variant>,
        args: &[Variant],
        line: u32,
    ) -> Res<(Variant, Option<Variant>)> {
        if args.len() != def.params.len() {
            return Err(ScriptError::new(
                line,
                format!(
                    "`{name}` takes {} argument(s), got {}",
                    def.params.len(),
                    args.len()
                ),
            ));
        }
        if self.frames.len() > self.limits.call_depth {
            return Err(ScriptError::new(line, "calls are nested too deeply"));
        }
        self.step(line)?;
        let mut scope = Scope::new();
        let method = this.is_some();
        if let Some(this) = this {
            scope.insert("self".to_string(), this);
        }
        for (p, a) in def.params.iter().zip(args) {
            scope.insert(p.clone(), a.clone());
        }
        self.frames.push(vec![scope]);
        self.under_way.push(Place {
            name: if class.is_empty() {
                name.to_string()
            } else {
                format!("{class}.{name}")
            },
            line,
            lent: self.lent.contains(class),
        });
        let depth = self.frames.len();
        let r = self.exec_block_in_place(&def.body);
        let this = self
            .frames
            .get_mut(depth - 1)
            .and_then(|f| f.first_mut())
            .filter(|_| method)
            .and_then(|s| s.remove("self"));
        self.frames.truncate(depth - 1);
        self.under_way.truncate(depth - 1);
        match r? {
            Flow::Return(v) => Ok((v, this)),
            _ => Ok((Variant::Nil, this)),
        }
    }

    /// The class `name` and those it extends, the furthest first.
    fn lineage(&self, name: &str, line: u32) -> Res<Vec<Rc<ClassDef>>> {
        let mut out = Vec::new();
        let mut next = Some(name);
        while let Some(name) = next {
            if out.len() >= MAX_LINEAGE {
                return Err(ScriptError::new(line, "classes extend each other"));
            }
            let class = self
                .classes
                .get(name)
                .ok_or_else(|| ScriptError::new(line, format!("unknown class `{name}`")))?;
            out.push(Rc::clone(class));
            next = class.base.as_deref();
        }
        out.reverse();
        Ok(out)
    }

    fn method_of(&self, class: &str, name: &str, line: u32) -> Res<Option<Rc<FnDef>>> {
        let lineage = self.lineage(class, line)?;
        Ok(lineage
            .iter()
            .rev()
            .find_map(|c| c.methods.get(name).cloned()))
    }

    /// A new object of `class`: its fields, then `init` with `args` if it has one.
    fn make(&mut self, class: &str, args: &[Variant], line: u32) -> Res<Variant> {
        let mut object = BTreeMap::new();
        object.insert(CLASS_KEY.to_string(), Variant::Str(class.to_string()));
        for c in self.lineage(class, line)? {
            for (field, value) in &c.fields {
                let value = self.eval(value)?;
                object.insert(field.clone(), value);
            }
        }
        let object = Variant::Dict(object);
        match self.method_of(class, "init", line)? {
            Some(init) => {
                let (_, made) = self.invoke(("init", class), &init, Some(object), args, line)?;
                Ok(made.unwrap_or(Variant::Nil))
            }
            None if args.is_empty() => Ok(object),
            None => Err(ScriptError::new(
                line,
                format!("`{class}` has no `init`, so it takes no arguments"),
            )),
        }
    }

    /// `target.name(args)`. What the method does to `self` is written back to `target` when it
    /// is a variable or a part of one.
    fn method(&mut self, target: &Expr, name: &str, args: &[Expr], line: u32) -> Res<Variant> {
        // The place is worked out once, so that its indices are not evaluated twice.
        let mut indices = Vec::new();
        let mut base = target;
        while let ExprKind::Index(inner, index) = &base.kind {
            indices.push(self.eval(index)?);
            base = inner;
        }
        indices.reverse();
        let (mut object, variable) = match &base.kind {
            ExprKind::Var(v) => {
                let value = self.lookup(v);
                let value =
                    value.ok_or_else(|| ScriptError::new(line, format!("`{v}` is not defined")))?;
                (value, Some(v))
            }
            _ => (self.eval(base)?, None),
        };
        for index in &indices {
            object = read_index(&object, index, line)?;
        }
        let class = match &object {
            Variant::Dict(d) => match d.get(CLASS_KEY) {
                Some(Variant::Str(class)) => class.clone(),
                _ => String::new(),
            },
            _ => String::new(),
        };
        let def = if class.is_empty() {
            None
        } else {
            self.method_of(&class, name, line)?
        };
        let Some(def) = def else {
            let what = if class.is_empty() {
                format!("a {}", object.type_name())
            } else {
                format!("`{class}`")
            };
            return Err(ScriptError::new(
                line,
                format!("{what} has no method `{name}`"),
            ));
        };
        let args = self.values(args)?;
        let (out, this) = self.invoke((name, &class), &def, Some(object), &args, line)?;
        if let (Some(variable), Some(this)) = (variable, this) {
            self.assign(variable, &indices, None, this, line)?;
        }
        Ok(out)
    }

    /// The built-in functions; `None` when `name` is not one of them.
    fn builtin(&mut self, name: &str, args: &[Variant], line: u32) -> Option<Res<Variant>> {
        let fail = |m: &str| Some(Err(ScriptError::new(line, format!("{name}: {m}"))));
        let r = match (name, args) {
            ("len", [v]) => match v {
                Variant::Array(a) => Variant::Int(a.len() as i64),
                Variant::Dict(d) => Variant::Int(d.len() as i64),
                Variant::Str(s) => Variant::Int(s.chars().count() as i64),
                _ => return fail("expects an array, dictionary or string"),
            },
            ("str", [v]) => Variant::Str(to_text(v)),
            ("int", [v]) => match v {
                Variant::Int(i) => Variant::Int(*i),
                Variant::Float(f) if f.is_finite() => Variant::Int(f.trunc() as i64),
                Variant::Bool(b) => Variant::Int(i64::from(*b)),
                Variant::Str(s) => s.trim().parse::<i64>().map_or(Variant::Nil, Variant::Int),
                _ => return fail("cannot convert"),
            },
            ("float", [v]) => match v {
                Variant::Int(i) => Variant::Float(*i as f64),
                Variant::Float(f) => Variant::Float(*f),
                Variant::Str(s) => match s.trim().parse::<f64>() {
                    Ok(f) if f.is_finite() => Variant::Float(f),
                    _ => Variant::Nil,
                },
                _ => return fail("cannot convert"),
            },
            ("type", [v]) => Variant::Str(v.type_name().to_string()),
            ("vec2", [x, y]) => match (num(x), num(y)) {
                (Some(x), Some(y)) if x.is_finite() && y.is_finite() => {
                    Variant::Vec2(Vec2::new(x as f32, y as f32))
                }
                _ => return fail("expects two numbers"),
            },
            ("vec3", [x, y, z]) => match (num(x), num(y), num(z)) {
                (Some(x), Some(y), Some(z)) if x.is_finite() && y.is_finite() && z.is_finite() => {
                    Variant::Vec3(Vec3::new(x as f32, y as f32, z as f32))
                }
                _ => return fail("expects three numbers"),
            },
            ("range", [n]) => match n {
                Variant::Int(n) => return Some(self.range(0, *n, 1, line)),
                _ => return fail("expects integers"),
            },
            ("range", [Variant::Int(a), Variant::Int(b)]) => {
                return Some(self.range(*a, *b, 1, line))
            }
            ("range", [Variant::Int(a), Variant::Int(b), Variant::Int(s)]) => {
                return Some(self.range(*a, *b, *s, line))
            }
            ("append", [Variant::Array(a), v]) => {
                if let Err(e) = self.check_len(a.len() + 1, line) {
                    return Some(Err(e));
                }
                let mut a = a.clone();
                a.push(v.clone());
                Variant::Array(a)
            }
            ("keys", [Variant::Dict(d)]) => {
                Variant::Array(d.keys().cloned().map(Variant::Str).collect())
            }
            ("abs", [v]) => match v {
                Variant::Int(i) => match i.checked_abs() {
                    Some(a) => Variant::Int(a),
                    None => return fail("overflow"),
                },
                Variant::Float(f) => Variant::Float(f.abs()),
                _ => return fail("expects a number"),
            },
            ("min", [a, b]) | ("max", [a, b]) => {
                let (Some(x), Some(y)) = (num(a), num(b)) else {
                    return fail("expects two numbers");
                };
                let pick_a = if name == "min" { x <= y } else { x >= y };
                if pick_a {
                    a.clone()
                } else {
                    b.clone()
                }
            }
            ("floor", [v]) | ("ceil", [v]) | ("sqrt", [v]) | ("sin", [v]) | ("cos", [v]) => {
                let Some(x) = num(v) else {
                    return fail("expects a number");
                };
                let y = match name {
                    "floor" => x.floor(),
                    "ceil" => x.ceil(),
                    "sqrt" => x.sqrt(),
                    "sin" => x.sin(),
                    _ => x.cos(),
                };
                return Some(finite(y, line));
            }
            ("round", [v]) | ("tan", [v]) => {
                let Some(x) = num(v) else {
                    return fail("expects a number");
                };
                let y = if name == "round" { x.round() } else { x.tan() };
                return Some(finite(y, line));
            }
            ("sign", [v]) => match v {
                Variant::Int(i) => Variant::Int(i.signum()),
                Variant::Float(f) if *f == 0.0 => Variant::Float(0.0),
                Variant::Float(f) => Variant::Float(f.signum()),
                _ => return fail("expects a number"),
            },
            ("atan2", [y, x]) => {
                let (Some(y), Some(x)) = (num(y), num(x)) else {
                    return fail("expects two numbers");
                };
                return Some(finite(y.atan2(x), line));
            }
            ("clamp", [v, low, high]) => {
                let (Some(x), Some(a), Some(b)) = (num(v), num(low), num(high)) else {
                    return fail("expects three numbers");
                };
                if x < a {
                    low.clone()
                } else if x > b {
                    high.clone()
                } else {
                    v.clone()
                }
            }
            ("lerp", [a, b, t]) => {
                let Some(t) = num(t) else {
                    return fail("expects a number to go by");
                };
                let (Some((x, kind)), Some((y, other))) = (parts_of(a), parts_of(b)) else {
                    return fail("expects numbers, vectors or colours");
                };
                if kind != other {
                    return fail("expects two of a kind");
                }
                let out: Vec<f64> = x.iter().zip(&y).map(|(x, y)| x + (y - x) * t).collect();
                return Some(of_parts(&out, kind, line));
            }
            // Between two angles the short way round.
            ("lerp_angle", [a, b, t]) => {
                let (Some(x), Some(y), Some(t)) = (num(a), num(b), num(t)) else {
                    return fail("expects three numbers");
                };
                let turn = std::f64::consts::TAU;
                let short = (y - x + turn / 2.0).rem_euclid(turn) - turn / 2.0;
                return Some(finite(x + short * t, line));
            }
            ("length", [v]) => match parts_of(v) {
                Some((x, 2 | 3)) => return Some(finite(dot(&x, &x).sqrt(), line)),
                _ => return fail("expects a vector"),
            },
            ("normalized", [v]) => match parts_of(v) {
                Some((x, kind @ (2 | 3))) => {
                    let length = dot(&x, &x).sqrt();
                    let out: Vec<f64> = x
                        .iter()
                        .map(|x| if length > 0.0 { x / length } else { 0.0 })
                        .collect();
                    return Some(of_parts(&out, kind, line));
                }
                _ => return fail("expects a vector"),
            },
            ("distance", [a, b]) | ("dot", [a, b]) => {
                let (Some((x, kind @ (2 | 3))), Some((y, other))) = (parts_of(a), parts_of(b))
                else {
                    return fail("expects two vectors");
                };
                if kind != other {
                    return fail("expects two of a kind");
                }
                let value = if name == "dot" {
                    dot(&x, &y)
                } else {
                    let apart: Vec<f64> = x.iter().zip(&y).map(|(x, y)| x - y).collect();
                    dot(&apart, &apart).sqrt()
                };
                return Some(finite(value, line));
            }
            ("exp", [v]) | ("log", [v]) | ("asin", [v]) | ("acos", [v]) | ("atan", [v]) => {
                let Some(x) = num(v) else {
                    return fail("expects a number");
                };
                let y = match name {
                    "exp" => x.exp(),
                    "log" => x.ln(),
                    "asin" => x.asin(),
                    "acos" => x.acos(),
                    _ => x.atan(),
                };
                return Some(finite(y, line));
            }
            ("deg_to_rad", [v]) | ("rad_to_deg", [v]) => {
                let Some(x) = num(v) else {
                    return fail("expects a number");
                };
                let y = match name {
                    "deg_to_rad" => x.to_radians(),
                    _ => x.to_degrees(),
                };
                return Some(finite(y, line));
            }
            ("pi", []) => return Some(finite(std::f64::consts::PI, line)),
            ("move_toward", [from, to, step]) => {
                let (Some(a), Some(b), Some(step)) = (num(from), num(to), num(step)) else {
                    return fail("expects three numbers");
                };
                let y = if (b - a).abs() <= step {
                    b
                } else {
                    a + step.copysign(b - a)
                };
                return Some(finite(y, line));
            }
            ("snapped", [v, step]) => {
                let (Some(x), Some(step)) = (num(v), num(step)) else {
                    return fail("expects two numbers");
                };
                let y = if step == 0.0 {
                    x
                } else {
                    (x / step).round() * step
                };
                return Some(finite(y, line));
            }
            ("wrap", [v, low, high]) => {
                let (Some(x), Some(a), Some(b)) = (num(v), num(low), num(high)) else {
                    return fail("expects three numbers");
                };
                let y = if b == a {
                    a
                } else {
                    a + (x - a).rem_euclid(b - a)
                };
                return Some(finite(y, line));
            }
            ("smoothstep", [from, to, v]) => {
                let (Some(a), Some(b), Some(x)) = (num(from), num(to), num(v)) else {
                    return fail("expects three numbers");
                };
                let t = if a == b {
                    f64::from(u8::from(x >= a))
                } else {
                    ((x - a) / (b - a)).clamp(0.0, 1.0)
                };
                return Some(finite(t * t * (3.0 - 2.0 * t), line));
            }
            ("pow", [a, b]) => {
                let (Some(x), Some(y)) = (num(a), num(b)) else {
                    return fail("expects two numbers");
                };
                return Some(finite(x.powf(y), line));
            }
            (
                "len" | "str" | "int" | "float" | "type" | "vec2" | "vec3" | "range" | "append"
                | "keys" | "abs" | "min" | "max" | "floor" | "ceil" | "sqrt" | "sin" | "cos"
                | "pow" | "round" | "tan" | "sign" | "atan2" | "clamp" | "lerp" | "length"
                | "normalized" | "distance" | "dot" | "exp" | "log" | "asin" | "acos" | "atan"
                | "deg_to_rad" | "rad_to_deg" | "pi" | "move_toward" | "snapped" | "wrap"
                | "smoothstep" | "lerp_angle",
                _,
            ) => return fail("wrong arguments"),
            _ => {
                return crate::library::call(name, args, self.limits.max_len)
                    .map(|r| r.map_err(|m| ScriptError::new(line, format!("{name}: {m}"))))
            }
        };
        Some(Ok(r))
    }

    fn range(&self, from: i64, to: i64, step: i64, line: u32) -> Res<Variant> {
        if step == 0 {
            return Err(ScriptError::new(line, "range: step cannot be zero"));
        }
        let diff = i128::from(to) - i128::from(from);
        let s = i128::from(step);
        let count: u128 = if (diff > 0 && s > 0) || (diff < 0 && s < 0) {
            ((diff.abs() + s.abs() - 1) / s.abs()) as u128
        } else {
            0
        };
        if count > self.limits.max_len as u128 {
            return Err(ScriptError::new(line, "range: too many items"));
        }
        let mut out = Vec::with_capacity(count as usize);
        let mut v = from;
        for _ in 0..count {
            out.push(Variant::Int(v));
            v = v.saturating_add(step);
        }
        Ok(Variant::Array(out))
    }
}

pub(crate) fn to_text(v: &Variant) -> String {
    match v {
        Variant::Nil => "nil".to_string(),
        Variant::Bool(b) => b.to_string(),
        Variant::Int(i) => i.to_string(),
        Variant::Float(f) => f.to_string(),
        Variant::Str(s) => s.clone(),
        Variant::Vec2(v) => format!("({}, {})", v.x, v.y),
        Variant::Vec3(v) => format!("({}, {}, {})", v.x, v.y, v.z),
        Variant::Array(a) => format!("[{}]", a.iter().map(to_text).collect::<Vec<_>>().join(", ")),
        Variant::Dict(d) => format!(
            "{{{}}}",
            d.iter()
                .map(|(k, v)| format!("{k}: {}", to_text(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        other => format!("<{}>", other.type_name()),
    }
}

fn index_of(v: &Variant, len: usize, line: u32) -> Res<usize> {
    match v {
        Variant::Int(i) if *i >= 0 && (*i as u64) < len as u64 => Ok(*i as usize),
        Variant::Int(_) => Err(ScriptError::new(line, "index out of range")),
        _ => Err(ScriptError::new(line, "an index must be an integer")),
    }
}

fn read_index(base: &Variant, index: &Variant, line: u32) -> Res<Variant> {
    match base {
        Variant::Array(a) => Ok(a
            .get(index_of(index, a.len(), line)?)
            .cloned()
            .unwrap_or_default()),
        Variant::Str(s) => {
            let chars: Vec<char> = s.chars().collect();
            let i = index_of(index, chars.len(), line)?;
            Ok(Variant::Str(
                chars.get(i).map(char::to_string).unwrap_or_default(),
            ))
        }
        Variant::Dict(d) => match index {
            Variant::Str(k) => Ok(d.get(k).cloned().unwrap_or_default()),
            _ => Err(ScriptError::new(line, "dictionary keys must be strings")),
        },
        Variant::Vec2(v) => component(&[v.x, v.y], "xy", index, line),
        Variant::Vec3(v) => component(&[v.x, v.y, v.z], "xyz", index, line),
        Variant::Color(c) => component(&[c.r, c.g, c.b, c.a], "rgba", index, line),
        other => Err(ScriptError::new(
            line,
            format!("cannot index a {}", other.type_name()),
        )),
    }
}

/// Puts `rhs`, or `var op rhs`, where `indices` lead to inside `var`.
fn write(
    var: &mut Variant,
    indices: &[Variant],
    op: Option<BinOp>,
    rhs: Variant,
    line: u32,
    max_len: usize,
) -> Res<()> {
    let new_from = |old: Variant, rhs: Variant| match op {
        None => Ok(rhs),
        Some(op) => binop(op, old, rhs, line, max_len),
    };
    // The part of a vector or a colour is not a value of its own, so it is written through.
    if let Some((last, path)) = indices.split_last() {
        let owner = place(var, path, line)?;
        if matches!(
            owner,
            Variant::Vec2(_) | Variant::Vec3(_) | Variant::Color(_)
        ) {
            let new = new_from(read_index(owner, last, line)?, rhs)?;
            return write_part(owner, last, &new, line);
        }
    }
    let slot = place(var, indices, line)?;
    *slot = new_from(slot.clone(), rhs)?;
    Ok(())
}

/// Which component `index` names: by its place, or by its letter in `names`.
fn part_of(names: &str, index: &Variant, line: u32) -> Res<usize> {
    match index {
        Variant::Str(name) => names
            .chars()
            .position(|c| name.chars().eq([c]))
            .ok_or_else(|| ScriptError::new(line, format!("there is no component `{name}`"))),
        other => index_of(other, names.len(), line),
    }
}

fn component(values: &[f32], names: &str, index: &Variant, line: u32) -> Res<Variant> {
    let i = part_of(names, index, line)?;
    let value = values.get(i).copied().unwrap_or_default();
    Ok(Variant::Float(f64::from(value)))
}

/// Writes one component of a vector or a colour.
fn write_part(owner: &mut Variant, index: &Variant, value: &Variant, line: u32) -> Res<()> {
    let number = match value {
        Variant::Int(i) => *i as f32,
        Variant::Float(f) => *f as f32,
        other => {
            return Err(ScriptError::new(
                line,
                format!("a component must be a number, not a {}", other.type_name()),
            ))
        }
    };
    let slot = match owner {
        Variant::Vec2(v) => match part_of("xy", index, line)? {
            0 => &mut v.x,
            _ => &mut v.y,
        },
        Variant::Vec3(v) => match part_of("xyz", index, line)? {
            0 => &mut v.x,
            1 => &mut v.y,
            _ => &mut v.z,
        },
        Variant::Color(c) => match part_of("rgba", index, line)? {
            0 => &mut c.r,
            1 => &mut c.g,
            2 => &mut c.b,
            _ => &mut c.a,
        },
        _ => return Err(ScriptError::new(line, "cannot assign to this")),
    };
    *slot = number;
    Ok(())
}

/// The slot `indices` leads to inside `var`; a missing dictionary key is created as `nil`.
fn place<'v>(var: &'v mut Variant, indices: &[Variant], line: u32) -> Res<&'v mut Variant> {
    let Some((first, rest)) = indices.split_first() else {
        return Ok(var);
    };
    let next = match var {
        Variant::Array(a) => {
            let i = index_of(first, a.len(), line)?;
            a.get_mut(i)
                .ok_or_else(|| ScriptError::new(line, "index out of range"))?
        }
        Variant::Dict(d) => match first {
            Variant::Str(k) => d.entry(k.clone()).or_default(),
            _ => return Err(ScriptError::new(line, "dictionary keys must be strings")),
        },
        other => {
            return Err(ScriptError::new(
                line,
                format!("cannot assign into a {}", other.type_name()),
            ))
        }
    };
    place(next, rest, line)
}

fn binop(op: BinOp, a: Variant, b: Variant, line: u32, max_len: usize) -> Res<Variant> {
    let bad = |a: &Variant, b: &Variant| {
        ScriptError::new(
            line,
            format!(
                "cannot apply {op:?} to a {} and a {}",
                a.type_name(),
                b.type_name()
            ),
        )
    };
    match op {
        BinOp::Eq => return Ok(Variant::Bool(values_equal(&a, &b))),
        BinOp::Ne => return Ok(Variant::Bool(!values_equal(&a, &b))),
        BinOp::And | BinOp::Or => return Ok(Variant::Bool(truthy(&a) && truthy(&b))),
        _ => {}
    }
    match (&a, &b) {
        (Variant::Int(x), Variant::Int(y)) => {
            let r = match op {
                BinOp::Add => x.checked_add(*y),
                BinOp::Sub => x.checked_sub(*y),
                BinOp::Mul => x.checked_mul(*y),
                BinOp::Div | BinOp::Rem if *y == 0 => {
                    return Err(ScriptError::new(line, "division by zero"))
                }
                BinOp::Div => x.checked_div(*y),
                BinOp::Rem => x.checked_rem(*y),
                BinOp::Lt => return Ok(Variant::Bool(x < y)),
                BinOp::Le => return Ok(Variant::Bool(x <= y)),
                BinOp::Gt => return Ok(Variant::Bool(x > y)),
                BinOp::Ge => return Ok(Variant::Bool(x >= y)),
                _ => None,
            };
            r.map(Variant::Int)
                .ok_or_else(|| ScriptError::new(line, "integer overflow"))
        }
        (Variant::Str(x), Variant::Str(y)) => match op {
            BinOp::Add => {
                if x.len() + y.len() > max_len {
                    return Err(ScriptError::new(line, "value is too large"));
                }
                Ok(Variant::Str(format!("{x}{y}")))
            }
            BinOp::Lt => Ok(Variant::Bool(x < y)),
            BinOp::Le => Ok(Variant::Bool(x <= y)),
            BinOp::Gt => Ok(Variant::Bool(x > y)),
            BinOp::Ge => Ok(Variant::Bool(x >= y)),
            _ => Err(bad(&a, &b)),
        },
        (Variant::Array(x), Variant::Array(y)) if op == BinOp::Add => {
            if x.len() + y.len() > max_len {
                return Err(ScriptError::new(line, "value is too large"));
            }
            Ok(Variant::Array(x.iter().chain(y).cloned().collect()))
        }
        (Variant::Vec2(x), Variant::Vec2(y)) => match op {
            BinOp::Add => Ok(Variant::Vec2(Vec2::new(x.x + y.x, x.y + y.y))),
            BinOp::Sub => Ok(Variant::Vec2(Vec2::new(x.x - y.x, x.y - y.y))),
            _ => Err(bad(&a, &b)),
        },
        (Variant::Vec3(x), Variant::Vec3(y)) => match op {
            BinOp::Add => Ok(Variant::Vec3(*x + *y)),
            BinOp::Sub => Ok(Variant::Vec3(*x - *y)),
            _ => Err(bad(&a, &b)),
        },
        (Variant::Vec3(v), s) | (s, Variant::Vec3(v)) if num(s).is_some() => {
            let k = num(s).unwrap_or(0.0) as f32;
            match op {
                BinOp::Mul if k.is_finite() => Ok(Variant::Vec3(*v * k)),
                BinOp::Div if matches!(a, Variant::Vec3(_)) && k != 0.0 && k.is_finite() => {
                    Ok(Variant::Vec3(Vec3::new(v.x / k, v.y / k, v.z / k)))
                }
                _ => Err(bad(&a, &b)),
            }
        }
        (Variant::Vec2(v), s) | (s, Variant::Vec2(v)) if num(s).is_some() => {
            let k = num(s).unwrap_or(0.0) as f32;
            match op {
                BinOp::Mul if k.is_finite() => Ok(Variant::Vec2(Vec2::new(v.x * k, v.y * k))),
                BinOp::Div if matches!(a, Variant::Vec2(_)) && k != 0.0 && k.is_finite() => {
                    Ok(Variant::Vec2(Vec2::new(v.x / k, v.y / k)))
                }
                _ => Err(bad(&a, &b)),
            }
        }
        _ => {
            let (Some(x), Some(y)) = (num(&a), num(&b)) else {
                return Err(bad(&a, &b));
            };
            match op {
                BinOp::Add => finite(x + y, line),
                BinOp::Sub => finite(x - y, line),
                BinOp::Mul => finite(x * y, line),
                BinOp::Div | BinOp::Rem if y == 0.0 => {
                    Err(ScriptError::new(line, "division by zero"))
                }
                BinOp::Div => finite(x / y, line),
                BinOp::Rem => finite(x % y, line),
                BinOp::Lt => Ok(Variant::Bool(x < y)),
                BinOp::Le => Ok(Variant::Bool(x <= y)),
                BinOp::Gt => Ok(Variant::Bool(x > y)),
                BinOp::Ge => Ok(Variant::Bool(x >= y)),
                _ => Err(bad(&a, &b)),
            }
        }
    }
}
