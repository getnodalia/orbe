// SPDX-License-Identifier: MIT
//! The buses of a running game: what the project says of them and what scripts change.

use orbe_audio::{Bus, Effect, Unit, MAX_EFFECTS, MAX_VOLUME};
use orbe_core::Variant;
use std::collections::{BTreeMap, BTreeSet};

/// Most buses a game has.
const MAX_BUSES: usize = 64;

/// The buses of a game and how loud each is.
#[derive(Default)]
pub(crate) struct Buses {
    buses: BTreeMap<String, Bus>,
    /// Those that changed since the front end last asked.
    changed: BTreeSet<String>,
    /// How loud each was when the front end last said.
    levels: BTreeMap<String, f32>,
}

/// A number a script gave to set an effect with.
fn number(value: &Variant) -> Option<f32> {
    let value = match value {
        Variant::Int(i) => *i as f32,
        Variant::Float(f) => *f as f32,
        _ => return None,
    };
    value.is_finite().then_some(value)
}

impl Buses {
    /// The bus `name` to be changed, there from now on.
    fn change(&mut self, name: &str) -> Result<&mut Bus, String> {
        if name.is_empty() {
            return Err("a bus has a name".into());
        }
        if self.buses.len() >= MAX_BUSES && !self.buses.contains_key(name) {
            return Err(format!("there are {MAX_BUSES} buses at most"));
        }
        self.changed.insert(name.to_string());
        let there = self.buses.entry(name.to_string());
        Ok(there.or_insert_with(|| Bus::new(name)))
    }

    /// Sets the whole of a bus.
    pub(crate) fn set(&mut self, bus: &Bus) {
        // One too many is not worth stopping the game: the project has fewer.
        if let Ok(there) = self.change(&bus.name) {
            *there = bus.clone();
        }
    }

    /// Sets the volume of a bus, from `0` to `4`. Says why not when it cannot.
    pub(crate) fn set_volume(&mut self, name: &str, volume: f64) -> Result<(), String> {
        if !volume.is_finite() {
            return Err("a volume is a finite number".into());
        }
        self.change(name)?.volume = (volume as f32).clamp(0.0, MAX_VOLUME);
        Ok(())
    }

    /// The volume of a bus, `1` while nothing has set it.
    pub(crate) fn volume(&self, name: &str) -> f32 {
        self.buses.get(name).map_or(1.0, |bus| bus.volume)
    }

    /// Makes a bus go into another; the master one when `into` is empty.
    pub(crate) fn send(&mut self, name: &str, into: &str) -> Result<(), String> {
        self.change(name)?.into = into.to_string();
        Ok(())
    }

    /// Puts an effect on a bus or changes the one it has. `value` is its first number, a
    /// dictionary with some of them by their names (and `by` and `off`), `true` for the effect as
    /// it is, or `false` to take it off, as does zero when the first number is not in decibels.
    pub(crate) fn set_effect(
        &mut self,
        name: &str,
        effect: &str,
        value: &Variant,
    ) -> Result<(), String> {
        let Some(kind) = Effect::named(effect) else {
            let all: Vec<_> = Effect::ALL.iter().map(|e| e.name()).collect();
            return Err(format!(
                "there is no effect `{effect}`: there are {}",
                all.join(", ")
            ));
        };
        let there = self.buses.get(name);
        let at = there.and_then(|bus| bus.effects.iter().position(|u| u.effect == kind));
        let had = there.zip(at).and_then(|(bus, at)| bus.effects.get(at));
        let mut unit = had.cloned().unwrap_or_else(|| Unit::new(kind));
        let mut keep = true;
        match value {
            Variant::Bool(on) => {
                keep = *on;
                unit.off = false;
            }
            Variant::Dict(numbers) => {
                for (key, value) in numbers {
                    match (key.as_str(), value) {
                        ("off", Variant::Bool(off)) => unit.off = *off,
                        ("by", Variant::Str(by)) => unit.by = by.clone(),
                        _ => {
                            let value = number(value)
                                .ok_or_else(|| format!("{effect}: `{key}` is not a number"))?;
                            if !unit.set(key, value) {
                                let all: Vec<_> = kind.params().iter().map(|p| p.name).collect();
                                return Err(format!(
                                    "{effect} has no `{key}`: it has {}",
                                    all.join(", ")
                                ));
                            }
                        }
                    }
                }
            }
            _ => {
                let value = number(value)
                    .ok_or_else(|| format!("{effect}: a number, a dictionary, true or false"))?;
                if let Some(first) = kind.params().first() {
                    keep = first.unit == "dB" || value > 0.0;
                    unit.set(first.name, value);
                }
            }
        }
        if !keep && at.is_none() {
            return Ok(());
        }
        let bus = self.change(name)?;
        match at {
            Some(at) if !keep => {
                bus.effects.remove(at);
            }
            Some(at) => {
                if let Some(there) = bus.effects.get_mut(at) {
                    *there = unit;
                }
            }
            None if bus.effects.len() >= MAX_EFFECTS => {
                return Err(format!("a bus has {MAX_EFFECTS} effects at most"));
            }
            None => bus.effects.push(unit),
        }
        Ok(())
    }

    /// The buses that changed since the last call, as they are now.
    pub(crate) fn take(&mut self) -> Vec<Bus> {
        std::mem::take(&mut self.changed)
            .iter()
            .filter_map(|name| self.buses.get(name).cloned())
            .collect()
    }

    /// Says how loud each side of each bus is.
    pub(crate) fn hear(&mut self, levels: Vec<(String, [f32; 2])>) {
        self.levels = levels
            .into_iter()
            .map(|(name, [left, right])| (name, left.max(right)))
            .collect();
    }

    /// How loud a bus is now, from 0 to 1 and beyond when it is too loud.
    pub(crate) fn level(&self, name: &str) -> f32 {
        self.levels.get(name).copied().unwrap_or(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dict(parts: &[(&str, Variant)]) -> Variant {
        Variant::Dict(
            parts
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        )
    }

    fn text(buses: &Buses, name: &str) -> String {
        buses.buses.get(name).map(Bus::to_text).unwrap_or_default()
    }

    #[test]
    fn an_effect_is_set_by_its_first_number_or_by_names_and_taken_off() {
        let mut b = Buses::default();
        b.set_effect("A", "echo", &Variant::Float(0.5)).unwrap();
        let more = dict(&[("repeats", Variant::Float(0.25)), ("mix", Variant::Int(1))]);
        b.set_effect("A", "echo", &more).unwrap();
        assert_eq!(text(&b, "A"), "1; echo 0.5 0.25 1");
        let duck = dict(&[
            ("ratio", Variant::Int(8)),
            ("by", Variant::from("Voices")),
            ("off", Variant::Bool(true)),
        ]);
        b.set_effect("A", "compressor", &duck).unwrap();
        assert!(text(&b, "A").ends_with("; off compressor -18 8 10 200 0 by Voices"));
        b.set_effect("A", "compressor", &Variant::Bool(true))
            .unwrap();
        assert!(!text(&b, "A").contains("off"));
        b.set_effect("A", "echo", &Variant::Int(0)).unwrap();
        // Zero decibels is a number like any other.
        b.set_effect("A", "limiter", &Variant::Int(0)).unwrap();
        assert_eq!(
            text(&b, "A"),
            "1; compressor -18 8 10 200 0 by Voices; limiter 0 100"
        );
        b.set_effect("A", "limiter", &Variant::Bool(false)).unwrap();
        b.set_effect("A", "compressor", &Variant::Bool(false))
            .unwrap();
        b.send("A", "Game").unwrap();
        assert_eq!(text(&b, "A"), "1; into Game");
        assert_eq!(b.take().len(), 1);
        assert!(b.take().is_empty());
        // Taking off what is not there makes no bus.
        b.set_effect("B", "echo", &Variant::Bool(false)).unwrap();
        assert!(b.take().is_empty());
    }

    #[test]
    fn what_is_wrong_is_said_and_changes_nothing() {
        let mut b = Buses::default();
        for (effect, value) in [
            ("hum", Variant::Int(1)),
            ("echo", Variant::from("loud")),
            ("echo", Variant::Float(f64::NAN)),
            ("echo", dict(&[("tune", Variant::Int(1))])),
            ("echo", dict(&[("time", Variant::from("long"))])),
        ] {
            assert!(b.set_effect("A", effect, &value).is_err(), "{effect}");
        }
        assert!(b.set_volume("", 1.0).is_err() && b.set_volume("A", f64::NAN).is_err());
        assert!(b.take().is_empty());
        for i in 0..200 {
            let _ = b.set_volume(&format!("{i}"), 1.0);
        }
        assert_eq!(b.take().len(), MAX_BUSES);
    }
}
