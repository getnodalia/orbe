// SPDX-License-Identifier: MIT
//! Calls on texts, lists and colours. None changes what it is given: each hands back a new value.

use orbe_core::Variant;
use orbe_math::{Color, Vec3};

/// The names this module answers to.
pub(crate) const NAMES: &[&str] = &[
    "upper",
    "format",
    "pad_zeros",
    "repeat",
    "lower",
    "trim",
    "split",
    "join",
    "replace",
    "find",
    "has",
    "starts_with",
    "ends_with",
    "slice",
    "insert",
    "remove",
    "sort",
    "reverse",
    "parse_json",
    "to_json",
    "color",
    "hsv",
    "cross",
];

const TOO_LARGE: &str = "value is too large";

/// A position counted from the end when negative, kept within `0..=len`.
fn place(at: i64, len: usize) -> usize {
    let len = len as i64;
    let at = if at < 0 { at.saturating_add(len) } else { at };
    at.clamp(0, len) as usize
}

/// Runs `name` on `args`, with texts and lists of at most `max` items. `None` when `name` is not
/// one of [`NAMES`].
pub(crate) fn call(name: &str, args: &[Variant], max: usize) -> Option<Result<Variant, String>> {
    NAMES.contains(&name).then(|| run(name, args, max))
}

fn run(name: &str, args: &[Variant], max: usize) -> Result<Variant, String> {
    use Variant::{Array, Bool, Int, Str};
    let text = |s: String| {
        if s.chars().count() > max {
            Err(TOO_LARGE.to_string())
        } else {
            Ok(Str(s))
        }
    };
    let list = |a: Vec<Variant>| {
        if a.len() > max {
            Err(TOO_LARGE.to_string())
        } else {
            Ok(Array(a))
        }
    };
    match (name, args) {
        // As `#rrggbb`, which is how pickers write it, or in parts of light as scenes do.
        ("color", [Str(s)]) => match Color::from_hex(s) {
            Some(c) => Ok(Variant::Color(c.to_linear())),
            None => Err("expects a colour like \"#dda10a\"".to_string()),
        },
        ("color", [_, _, _] | [_, _, _, _]) => match numbers(args)?.as_slice() {
            [r, g, b, rest @ ..] => {
                let a = rest.first().copied().unwrap_or(1.0);
                Ok(Variant::Color(Color::new(*r, *g, *b, a)))
            }
            _ => Err("expects three or four numbers".to_string()),
        },
        ("hsv", [_, _, _]) => match numbers(args)?.as_slice() {
            [h, s, v] => {
                let channel = |n: f32| {
                    let k = (n + h * 6.0).rem_euclid(6.0);
                    v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
                };
                let c = Color::new(channel(5.0), channel(3.0), channel(1.0), 1.0);
                Ok(Variant::Color(c.to_linear()))
            }
            _ => Err("expects three numbers".to_string()),
        },
        ("cross", [Variant::Vec3(a), Variant::Vec3(b)]) => {
            let c = Vec3::new(
                a.y * b.z - a.z * b.y,
                a.z * b.x - a.x * b.z,
                a.x * b.y - a.y * b.x,
            );
            if !c.is_finite() {
                return Err(TOO_LARGE.to_string());
            }
            Ok(Variant::Vec3(c))
        }
        // `{0}`, `{1}`... take the values of the list, in one pass.
        ("format", [Str(s), Array(values)]) => {
            let mut out = String::new();
            let mut rest = s.as_str();
            while let Some((before, after)) = rest.split_once('{') {
                out.push_str(before);
                let held = after.split_once('}').and_then(|(n, tail)| {
                    let value = values.get(n.parse::<usize>().ok()?)?;
                    Some((value, tail))
                });
                match held {
                    Some((Str(v), tail)) => {
                        out.push_str(v);
                        rest = tail;
                    }
                    Some((v, tail)) => {
                        out.push_str(&crate::interp::to_text(v));
                        rest = tail;
                    }
                    None => {
                        out.push('{');
                        rest = after;
                    }
                }
                if out.len() > max.saturating_mul(4) {
                    return Err(TOO_LARGE.to_string());
                }
            }
            out.push_str(rest);
            text(out)
        }
        ("pad_zeros", [Int(n), Int(width)]) => {
            let width = usize::try_from(*width).unwrap_or(0).min(64);
            let digits = format!("{:0width$}", n.unsigned_abs());
            text(if *n < 0 { format!("-{digits}") } else { digits })
        }
        ("repeat", [Str(s), Int(times)]) => {
            let times = usize::try_from(*times).unwrap_or(0);
            if s.len().saturating_mul(times) > max.saturating_mul(4) {
                return Err(TOO_LARGE.to_string());
            }
            text(s.repeat(times))
        }
        ("upper", [Str(s)]) => text(s.to_uppercase()),
        ("lower", [Str(s)]) => text(s.to_lowercase()),
        ("trim", [Str(s)]) => text(s.trim().to_string()),
        ("split", [Str(s), Str(by)]) if !by.is_empty() => {
            list(s.split(by.as_str()).map(|p| Str(p.to_string())).collect())
        }
        ("join", [Array(a), Str(by)]) => {
            let mut out = String::new();
            for (i, item) in a.iter().enumerate() {
                if i > 0 {
                    out.push_str(by);
                }
                match item {
                    Str(s) => out.push_str(s),
                    other => out.push_str(&crate::interp::to_text(other)),
                }
                if out.len() > max.saturating_mul(4) {
                    return Err(TOO_LARGE.to_string());
                }
            }
            text(out)
        }
        ("replace", [Str(s), Str(from), Str(to)]) if !from.is_empty() => {
            let grows = s.matches(from.as_str()).count().saturating_mul(to.len());
            if grows > max.saturating_mul(4) {
                return Err(TOO_LARGE.to_string());
            }
            text(s.replace(from.as_str(), to))
        }
        // Where it first is, or -1.
        ("find", [Str(s), Str(what)]) => Ok(Int(s.find(what.as_str()).map_or(-1, |byte| {
            s.get(..byte).map_or(0, |t| t.chars().count()) as i64
        }))),
        ("find", [Array(a), v]) => Ok(Int(a.iter().position(|x| x == v).map_or(-1, |i| i as i64))),
        ("has", [Str(s), Str(what)]) => Ok(Bool(s.contains(what.as_str()))),
        ("has", [Array(a), v]) => Ok(Bool(a.contains(v))),
        ("has", [Variant::Dict(d), Str(key)]) => Ok(Bool(d.contains_key(key))),
        ("starts_with", [Str(s), Str(what)]) => Ok(Bool(s.starts_with(what.as_str()))),
        ("ends_with", [Str(s), Str(what)]) => Ok(Bool(s.ends_with(what.as_str()))),
        ("slice", [whole, Int(from), rest @ ..]) if rest.len() <= 1 => {
            let to = match rest {
                [] => None,
                [Int(to)] => Some(*to),
                _ => return Err("wrong arguments".to_string()),
            };
            match whole {
                Str(s) => {
                    let len = s.chars().count();
                    let start = place(*from, len);
                    let end = to.map_or(len, |t| place(t, len));
                    let part = s.chars().skip(start).take(end.saturating_sub(start));
                    text(part.collect())
                }
                Array(a) => {
                    let start = place(*from, a.len());
                    let end = to.map_or(a.len(), |t| place(t, a.len()));
                    list(a.get(start..end.max(start)).unwrap_or(&[]).to_vec())
                }
                _ => Err("expects a text or a list".to_string()),
            }
        }
        ("insert", [Array(a), Int(at), v]) => {
            let mut a = a.clone();
            let at = place(*at, a.len());
            a.insert(at, v.clone());
            list(a)
        }
        ("remove", [Array(a), Int(at)]) => {
            let at = if *at < 0 {
                at.saturating_add(a.len() as i64)
            } else {
                *at
            };
            let mut a = a.clone();
            match usize::try_from(at) {
                Ok(at) if at < a.len() => {
                    a.remove(at);
                    list(a)
                }
                _ => Err("there is nothing at that place".to_string()),
            }
        }
        ("remove", [Variant::Dict(d), Str(key)]) => {
            let mut d = d.clone();
            d.remove(key);
            Ok(Variant::Dict(d))
        }
        ("sort", [Array(a)]) => sorted(a).and_then(list),
        ("reverse", [Array(a)]) => list(a.iter().rev().cloned().collect()),
        // `nil` when the text is not JSON or is too large to hold.
        ("parse_json", [Str(s)]) => Ok(serde_json::from_str(s)
            .ok()
            .and_then(|v| from_json(v, max))
            .unwrap_or(Variant::Nil)),
        ("to_json", [v]) => text(into_json(v).to_string()),
        _ => Err("wrong arguments".to_string()),
    }
}

/// A JSON value as the language holds it, `None` when a text or a list has more than `max` items.
/// The parser bounds how deep it goes.
fn from_json(v: serde_json::Value, max: usize) -> Option<Variant> {
    use serde_json::Value;
    Some(match v {
        Value::Null => Variant::Nil,
        Value::Bool(b) => Variant::Bool(b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => Variant::Int(i),
            None => Variant::Float(n.as_f64()?),
        },
        Value::String(s) => {
            if s.chars().count() > max {
                return None;
            }
            Variant::Str(s)
        }
        Value::Array(a) => {
            if a.len() > max {
                return None;
            }
            let items: Option<Vec<_>> = a.into_iter().map(|v| from_json(v, max)).collect();
            Variant::Array(items?)
        }
        Value::Object(o) => {
            if o.len() > max {
                return None;
            }
            let entries: Option<_> = o
                .into_iter()
                .map(|(k, v)| from_json(v, max).map(|v| (k, v)))
                .collect();
            Variant::Dict(entries?)
        }
    })
}

/// What a call that only takes numbers was given.
fn numbers(args: &[Variant]) -> Result<Vec<f32>, String> {
    let one = |v: &Variant| match v {
        Variant::Int(i) => Some(*i as f32),
        Variant::Float(f) => Some(*f as f32).filter(|f| f.is_finite()),
        _ => None,
    };
    let all: Option<Vec<f32>> = args.iter().map(one).collect();
    all.ok_or_else(|| "expects numbers".to_string())
}

/// A value as JSON; vectors and colours are lists of their parts.
fn into_json(v: &Variant) -> serde_json::Value {
    use serde_json::Value;
    match v {
        Variant::Nil => Value::Null,
        Variant::Bool(b) => Value::from(*b),
        Variant::Int(i) => Value::from(*i),
        Variant::Float(f) => Value::from(*f),
        Variant::Str(s) => Value::from(s.as_str()),
        Variant::Vec2(v) => Value::from(vec![v.x, v.y]),
        Variant::Vec3(v) => Value::from(vec![v.x, v.y, v.z]),
        Variant::Color(c) => Value::from(vec![c.r, c.g, c.b, c.a]),
        Variant::Array(a) => Value::Array(a.iter().map(into_json).collect()),
        Variant::Dict(d) => {
            Value::Object(d.iter().map(|(k, v)| (k.clone(), into_json(v))).collect())
        }
    }
}

/// Numbers from small to large, or texts from a to z.
fn sorted(a: &[Variant]) -> Result<Vec<Variant>, String> {
    let number = |v: &Variant| match v {
        Variant::Int(i) => Some(*i as f64),
        Variant::Float(f) => Some(*f),
        _ => None,
    };
    let mut out = a.to_vec();
    if a.iter().all(|v| number(v).is_some()) {
        out.sort_by(|x, y| {
            number(x)
                .unwrap_or_default()
                .total_cmp(&number(y).unwrap_or_default())
        });
    } else if a.iter().all(|v| matches!(v, Variant::Str(_))) {
        out.sort_by(|x, y| match (x, y) {
            (Variant::Str(x), Variant::Str(y)) => x.cmp(y),
            _ => std::cmp::Ordering::Equal,
        });
    } else {
        return Err("sorts only numbers, or only texts".to_string());
    }
    Ok(out)
}
