// SPDX-License-Identifier: MIT
//! What a script asks to happen over time: `tween(path, property, to, seconds[, ease])` takes a
//! property of a node from what it is to `to`, and `after(seconds, function)` calls a function of
//! the node's own script later. Both run on game time.
//!
//! `ease` is `"linear"` (the default), `"in"`, `"out"` or `"in_out"`. Numbers, vectors and colours
//! can be tweened. A new tween of a property replaces the one going on.

use orbe_core::{Handle, Variant};
use orbe_math::{Color, Vec2, Vec3};
use orbe_scene::{Node, SceneTree};

/// Most tweens, and most delayed calls, at once; more are refused.
pub(crate) const MAX_WAITING: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ease {
    Linear,
    In,
    Out,
    InOut,
}

impl Ease {
    pub(crate) fn of(name: &str) -> Option<Ease> {
        match name {
            "linear" => Some(Ease::Linear),
            "in" => Some(Ease::In),
            "out" => Some(Ease::Out),
            "in_out" => Some(Ease::InOut),
            _ => None,
        }
    }

    /// How far along the way a value is when `t` of the time has passed.
    fn way(self, t: f64) -> f64 {
        match self {
            Ease::Linear => t,
            Ease::In => t * t,
            Ease::Out => t * (2.0 - t),
            Ease::InOut => t * t * (3.0 - 2.0 * t),
        }
    }
}

struct Tween {
    node: Handle<Node>,
    property: String,
    from: Variant,
    to: Variant,
    length: f64,
    gone: f64,
    ease: Ease,
}

struct Later {
    node: Handle<Node>,
    function: String,
    left: f64,
}

/// The tweens and delayed calls of a running game.
#[derive(Default)]
pub(crate) struct Tweens {
    tweens: Vec<Tween>,
    later: Vec<Later>,
}

/// `from` taken `way` of the way to `to`, when they can be mixed.
fn mixed(from: &Variant, to: &Variant, way: f64) -> Option<Variant> {
    let number = |a: f64, b: f64| a + (b - a) * way;
    let float = |a: f32, b: f32| number(a.into(), b.into()) as f32;
    Some(match (from, to) {
        (Variant::Int(a), Variant::Int(b)) => {
            Variant::Int(number(*a as f64, *b as f64).round() as i64)
        }
        (Variant::Float(a), Variant::Float(b)) => Variant::Float(number(*a, *b)),
        (Variant::Int(a), Variant::Float(b)) => Variant::Float(number(*a as f64, *b)),
        (Variant::Float(a), Variant::Int(b)) => Variant::Float(number(*a, *b as f64)),
        (Variant::Vec2(a), Variant::Vec2(b)) => {
            Variant::Vec2(Vec2::new(float(a.x, b.x), float(a.y, b.y)))
        }
        (Variant::Vec3(a), Variant::Vec3(b)) => {
            Variant::Vec3(Vec3::new(float(a.x, b.x), float(a.y, b.y), float(a.z, b.z)))
        }
        (Variant::Color(a), Variant::Color(b)) => Variant::Color(Color {
            r: float(a.r, b.r),
            g: float(a.g, b.g),
            b: float(a.b, b.b),
            a: float(a.a, b.a),
        }),
        _ => return None,
    })
}

impl Tweens {
    /// Starts taking `property` of `node` from `from` to `to` in `length` seconds.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn tween(
        &mut self,
        node: Handle<Node>,
        property: &str,
        from: Variant,
        to: Variant,
        length: f64,
        ease: Ease,
    ) -> Result<(), String> {
        if mixed(&from, &to, 0.0).is_none() {
            return Err(format!(
                "cannot tween a {} to a {}",
                from.type_name(),
                to.type_name()
            ));
        }
        self.tweens
            .retain(|t| t.node != node || t.property != property);
        if self.tweens.len() >= MAX_WAITING {
            return Err("too many tweens at once".to_string());
        }
        self.tweens.push(Tween {
            node,
            property: property.to_string(),
            from,
            to,
            length: length.max(0.0),
            gone: 0.0,
            ease,
        });
        Ok(())
    }

    /// Calls `function` of `node` in `seconds`.
    pub(crate) fn after(
        &mut self,
        node: Handle<Node>,
        seconds: f64,
        function: &str,
    ) -> Result<(), String> {
        if self.later.len() >= MAX_WAITING {
            return Err("too many calls waiting".to_string());
        }
        self.later.push(Later {
            node,
            function: function.to_string(),
            left: seconds.max(0.0),
        });
        Ok(())
    }

    /// Moves everything on by `dt` seconds and returns the calls that are due.
    pub(crate) fn step(&mut self, tree: &mut SceneTree, dt: f64) -> Vec<(Handle<Node>, String)> {
        self.tweens.retain_mut(|t| {
            if tree.node(t.node).is_none() {
                return false;
            }
            t.gone += dt;
            let done = t.gone >= t.length - 1e-9;
            let value = if done {
                Some(t.to.clone())
            } else {
                mixed(&t.from, &t.to, t.ease.way(t.gone / t.length))
            };
            if let Some(value) = value {
                let _ = tree.set_property(t.node, &t.property, value);
            }
            !done
        });
        let mut due = Vec::new();
        self.later.retain_mut(|l| {
            if tree.node(l.node).is_none() {
                return false;
            }
            l.left -= dt;
            let waits = l.left > 1e-9;
            if !waits {
                due.push((l.node, std::mem::take(&mut l.function)));
            }
            waits
        });
        due
    }
}
