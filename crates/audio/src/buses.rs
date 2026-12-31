// SPDX-License-Identifier: MIT
//! The buses of a mixing desk: what plays on each goes through its effects and its volume, and
//! then into another bus or straight to the master one.

use crate::effects::{to_db, Effect, Unit, Working};

/// The bus every sound ends up on.
pub const MASTER: &str = "Master";
/// Most effects a bus has.
pub const MAX_EFFECTS: usize = 12;
/// The loudest a bus can be, four times as loud as its sounds.
pub const MAX_VOLUME: f32 = 4.0;
/// Most buses a mixer has.
pub(crate) const MAX_BUSES: usize = 64;

/// A bus as it is set.
#[derive(Clone, Debug, PartialEq)]
pub struct Bus {
    /// What sounds, scripts and other buses call it.
    pub name: String,
    /// How loud it is, from `0` to [`MAX_VOLUME`].
    pub volume: f32,
    /// The bus it goes into; [`MASTER`] when empty.
    pub into: String,
    /// What its sound goes through, in order, before its volume.
    pub effects: Vec<Unit>,
}

impl Bus {
    /// A bus that changes nothing.
    pub fn new(name: &str) -> Bus {
        Bus {
            name: name.to_string(),
            volume: 1.0,
            into: String::new(),
            effects: Vec::new(),
        }
    }

    /// Whether a bus can be called `name` in a project file.
    pub fn is_name(name: &str) -> bool {
        !name.trim().is_empty()
            && name.trim() == name
            && !name.starts_with('#')
            && !name.contains(['=', '[', ';', '\n', '\r'])
    }

    /// What follows the name of the bus in a project file: its volume, and then what else it has
    /// after semicolons, as in `0.5; into Game; off echo 0.3 0.4 0.5; compressor -18 4 by Voices`.
    /// The numbers of an effect come in the order of [`Effect::params`].
    pub fn to_text(&self) -> String {
        let mut out = self.volume.to_string();
        if !self.into.is_empty() {
            out.push_str("; into ");
            out.push_str(&self.into);
        }
        for unit in &self.effects {
            out.push_str("; ");
            if unit.off {
                out.push_str("off ");
            }
            out.push_str(unit.effect.name());
            for (value, _) in unit.values.iter().zip(unit.effect.params()) {
                out.push(' ');
                out.push_str(&value.to_string());
            }
            if !unit.by.is_empty() {
                out.push_str(" by ");
                out.push_str(&unit.by);
            }
        }
        out
    }

    /// The bus `name` with what [`Bus::to_text`] says of it, or why it cannot be read.
    pub fn parse(name: &str, text: &str) -> Result<Bus, String> {
        let mut bus = Bus::new(name);
        let mut parts = text.split(';').map(str::trim);
        bus.volume = parts
            .next()
            .and_then(|v| v.parse().ok())
            .ok_or("a volume must be a number")?;
        for part in parts.filter(|p| !p.is_empty()) {
            match part.strip_prefix("into ") {
                Some(into) => bus.into = into.trim().to_string(),
                None => bus.effects.push(unit(part)?),
            }
        }
        bus.check()?;
        Ok(bus)
    }

    /// Says what is wrong with it, if anything.
    pub fn check(&self) -> Result<(), String> {
        let name = &self.name;
        if !Bus::is_name(name) {
            return Err(format!("`{name}` is not a bus name"));
        }
        if !(0.0..=MAX_VOLUME).contains(&self.volume) {
            return Err(format!("{name}: a volume is from 0 to {MAX_VOLUME}"));
        }
        let others = self.effects.iter().map(|unit| &unit.by);
        for other in others.chain([&self.into]) {
            if !other.is_empty() && !Bus::is_name(other) {
                return Err(format!("{name}: `{other}` is not a bus name"));
            }
        }
        if self.effects.len() > MAX_EFFECTS {
            return Err(format!("{name}: a bus has {MAX_EFFECTS} effects at most"));
        }
        for unit in &self.effects {
            for (value, param) in unit.values.iter().zip(unit.effect.params()) {
                if !(param.least..=param.most).contains(value) {
                    return Err(format!(
                        "{name}: the {} of {} is from {} to {}",
                        param.name,
                        unit.effect.name(),
                        param.least,
                        param.most
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Reads an effect: `off`, its name, its numbers and `by` a bus, all but the name if need be.
fn unit(text: &str) -> Result<Unit, String> {
    let (text, by) = text.split_once(" by ").unwrap_or((text, ""));
    let mut words = text.split_whitespace().peekable();
    let off = words.next_if_eq(&"off").is_some();
    let name = words.next().unwrap_or_default();
    let effect = Effect::named(name).ok_or_else(|| format!("there is no effect `{name}`"))?;
    let mut unit = Unit::new(effect);
    unit.off = off;
    unit.by = by.trim().to_string();
    let mut slots = unit.values.iter_mut().zip(effect.params());
    for word in words {
        let (slot, _) = slots
            .next()
            .ok_or_else(|| format!("{name} has {} numbers", effect.params().len()))?;
        *slot = word
            .parse()
            .map_err(|_| format!("{name}: `{word}` is not a number"))?;
    }
    Ok(unit)
}

/// A bus at work.
struct Channel {
    bus: Bus,
    /// Its effects, each with the channel it listens to.
    chain: Vec<(Working, Option<usize>)>,
    /// The channel it goes into; none for the master one.
    into: Option<usize>,
    /// The stretch of sound being mixed.
    sound: Vec<f32>,
    /// The volume at the end of the last stretch.
    gain: f32,
    /// Whether it is kept from being heard, and how much of it was at the end of the last stretch.
    shut: bool,
    open: f32,
    peak: [f32; 2],
}

impl Channel {
    fn new(bus: Bus) -> Channel {
        Channel {
            gain: bus.volume,
            bus,
            chain: Vec::new(),
            into: None,
            sound: Vec::new(),
            shut: false,
            open: 1.0,
            peak: [0.0; 2],
        }
    }
}

/// All the buses of a mixer; the first is always the master one.
pub(crate) struct Desk {
    rate: u32,
    channels: Vec<Channel>,
    /// The channels in the order they are mixed, each after those that go into it.
    order: Vec<usize>,
    /// The buses listened to on their own, and those kept quiet.
    only: Vec<String>,
    muted: Vec<String>,
    /// Where what is on no bus is mixed while it is not to be heard.
    unheard: Vec<f32>,
}

impl Desk {
    pub(crate) fn new(rate: u32) -> Desk {
        Desk {
            rate,
            channels: vec![Channel::new(Bus::new(MASTER))],
            order: vec![0],
            only: Vec::new(),
            muted: Vec::new(),
            unheard: Vec::new(),
        }
    }

    fn find(&self, name: &str) -> Option<usize> {
        self.channels.iter().position(|c| c.bus.name == name)
    }

    /// Sets a bus, new or not; what its effects are still ringing goes on.
    pub(crate) fn set(&mut self, bus: &Bus) {
        let mut bus = bus.clone();
        bus.volume = if bus.volume.is_finite() {
            bus.volume.clamp(0.0, MAX_VOLUME)
        } else {
            1.0
        };
        bus.effects.truncate(MAX_EFFECTS);
        let rate = self.rate;
        let at = match self.find(&bus.name) {
            Some(at) => at,
            None if self.channels.len() < MAX_BUSES => {
                self.channels.push(Channel::new(bus.clone()));
                self.channels.len() - 1
            }
            None => return,
        };
        let Some(channel) = self.channels.get_mut(at) else {
            return;
        };
        let mut old = std::mem::take(&mut channel.chain);
        for unit in &bus.effects {
            let same = old.iter().position(|(working, _)| working.is(unit));
            let working = match same {
                Some(i) => {
                    let mut working = old.remove(i).0;
                    working.set(unit);
                    working
                }
                None => Working::new(unit, rate),
            };
            channel.chain.push((working, None));
        }
        channel.bus = bus;
        self.link();
    }

    /// Makes sure there is a bus `name`, as one that changes nothing when nobody has set it: its
    /// loudness is measured, it can be kept quiet, and an effect can go by it.
    pub(crate) fn join(&mut self, name: &str) {
        if !name.is_empty() && self.find(name).is_none() {
            self.set(&Bus::new(name));
        }
    }

    /// Lets only some buses be heard, all of them when `only` is empty, and keeps some quiet.
    pub(crate) fn listen(&mut self, only: &[String], muted: &[String]) {
        self.only = only.to_vec();
        self.muted = muted.to_vec();
        self.link();
    }

    /// The channel `from` goes into as its bus says it: none that is not there, nor itself.
    fn said(&self, from: usize) -> Option<usize> {
        let into = &self.channels.get(from)?.bus.into;
        self.find(into).filter(|at| *at != from && from != 0)
    }

    /// The channels a sound on `from` goes through after it, but for the master one.
    fn way(&self, from: usize) -> Vec<usize> {
        let mut way = Vec::new();
        let mut at = from;
        while let Some(next) = self.channels.get(at).and_then(|c| c.into) {
            if next == 0 || way.len() > MAX_BUSES {
                break;
            }
            way.push(next);
            at = next;
        }
        way
    }

    /// Works out what goes into what, in which order, and what is heard.
    fn link(&mut self) {
        let count = self.channels.len();
        let mut into = vec![None; count];
        for (from, into) in into.iter_mut().enumerate().skip(1) {
            // Those that go round in a circle go to the master bus.
            let mut at = from;
            let mut round = false;
            for _ in 0..count {
                match self.said(at) {
                    Some(next) => at = next,
                    None => break,
                }
                round |= at == from;
            }
            *into = Some(if round {
                0
            } else {
                self.said(from).unwrap_or(0)
            });
        }
        for (channel, into) in self.channels.iter_mut().zip(into) {
            channel.into = into;
        }
        let names: Vec<String> = self.channels.iter().map(|c| c.bus.name.clone()).collect();
        for channel in &mut self.channels {
            for (working, by) in &mut channel.chain {
                *by = names.iter().position(|n| n == working.by());
            }
        }
        self.order.clear();
        let mut seen = vec![false; count];
        self.visit(0, &mut seen);
        let only: Vec<usize> = self.only.iter().filter_map(|n| self.find(n)).collect();
        let only: Vec<usize> = only.into_iter().filter(|at| *at != 0).collect();
        let kept: Vec<usize> = only.iter().flat_map(|at| self.way(*at)).collect();
        let shut: Vec<bool> = names
            .iter()
            .enumerate()
            .map(|(at, name)| {
                let alone = || {
                    at == 0
                        || only.contains(&at)
                        || kept.contains(&at)
                        || self.way(at).iter().any(|w| only.contains(w))
                };
                self.muted.contains(name) || !only.is_empty() && !alone()
            })
            .collect();
        for (channel, shut) in self.channels.iter_mut().zip(shut) {
            channel.shut = shut;
        }
    }

    /// Puts what `at` needs, and then `at`, in the order.
    fn visit(&mut self, at: usize, seen: &mut [bool]) {
        match seen.get_mut(at) {
            Some(seen) if !*seen => *seen = true,
            _ => return,
        }
        let heard = self.channels.get(at).into_iter().flat_map(|c| &c.chain);
        let mut needs: Vec<usize> = heard.filter_map(|(_, by)| *by).collect();
        let from = self.channels.iter().enumerate();
        needs.extend(from.filter(|(_, c)| c.into == Some(at)).map(|(i, _)| i));
        for need in needs {
            self.visit(need, seen);
        }
        self.order.push(at);
    }

    /// Whether any bus has effects, which may ring on.
    pub(crate) fn has_effects(&self) -> bool {
        self.channels.iter().any(|c| !c.chain.is_empty())
    }

    /// Makes room for a stretch of `samples`.
    pub(crate) fn begin(&mut self, samples: usize) {
        let sounds = self.channels.iter_mut().map(|c| &mut c.sound);
        for sound in sounds.chain([&mut self.unheard]) {
            sound.clear();
            sound.resize(samples, 0.0);
        }
    }

    /// Where what plays on `name` is mixed.
    pub(crate) fn place(&mut self, name: &str) -> &mut Vec<f32> {
        let named = self.find(name);
        // What is on no bus is not on the ones listened to either.
        let some = self.only.iter().any(|n| n != MASTER);
        if named.is_none() && some {
            return &mut self.unheard;
        }
        match self.channels.get_mut(named.unwrap_or(0)) {
            Some(channel) => &mut channel.sound,
            None => &mut self.unheard,
        }
    }

    /// Takes every bus through its effects and its volume to where it goes, and the master one
    /// into `out`.
    pub(crate) fn finish(&mut self, out: &mut [f32]) {
        let part = 1.0 / (out.len() / 2).max(1) as f32;
        for at in &self.order {
            let Some(channel) = self.channels.get_mut(*at) else {
                continue;
            };
            let mut sound = std::mem::take(&mut channel.sound);
            let mut chain = std::mem::take(&mut channel.chain);
            for (working, by) in &mut chain {
                let other = by.filter(|by| by != at);
                let other = other.and_then(|by| self.channels.get(by));
                working.process(&mut sound, other.map(|c| c.sound.as_slice()));
            }
            let Some(channel) = self.channels.get_mut(*at) else {
                continue;
            };
            channel.chain = chain;
            let mut gain = channel.gain;
            let step = (channel.bus.volume - gain) * part;
            for frame in sound.as_chunks_mut::<2>().0 {
                gain += step;
                for sample in frame {
                    *sample *= gain;
                }
            }
            channel.gain = channel.bus.volume;
            let mut open = channel.open;
            let goal = if channel.shut { 0.0 } else { 1.0 };
            let step = (goal - open) * part;
            channel.open = goal;
            let into = channel.into;
            let mut peak = [0.0f32; 2];
            let target = match into {
                Some(into) => self.channels.get_mut(into).map(|c| c.sound.as_mut_slice()),
                None => Some(&mut *out),
            };
            if let Some(target) = target {
                let frames = sound.as_chunks::<2>().0.iter();
                for (frame, target) in frames.zip(target.as_chunks_mut::<2>().0) {
                    open += step;
                    for ((sample, target), peak) in frame.iter().zip(target).zip(&mut peak) {
                        let heard = sample * open;
                        *target += heard;
                        *peak = peak.max(heard.abs());
                    }
                }
            }
            if let Some(channel) = self.channels.get_mut(*at) {
                channel.sound = sound;
                channel.peak = peak;
            }
        }
    }

    /// How loud each side of each bus got in the last stretch.
    pub(crate) fn levels(&self) -> impl Iterator<Item = (&str, [f32; 2])> {
        self.channels.iter().map(|c| (c.bus.name.as_str(), c.peak))
    }
}

/// Where a loudness is on a meter that goes from `least` decibels to none, from 0 to 1.
pub fn meter(peak: f32, least: f32) -> f32 {
    (1.0 - to_db(peak) / least.min(-1.0)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bus(name: &str, text: &str) -> Bus {
        Bus::parse(name, text).unwrap()
    }

    /// The desk's output, at its middle, of a steady 0.5 on each of `on`.
    fn steady(desk: &mut Desk, on: &[&str]) -> f32 {
        let mut out = vec![0.0; 2000];
        for _ in 0..8 {
            desk.begin(out.len());
            for name in on {
                desk.place(name).iter_mut().for_each(|s| *s += 0.5);
            }
            out.fill(0.0);
            desk.finish(&mut out);
        }
        out[1000]
    }

    #[test]
    fn a_bus_is_written_and_read_back_and_a_bad_one_is_refused() {
        let text = "0.5; into The game; lowpass 800 2; off echo 0.25 0.5 1; \
                    compressor -30 8 5 250 3 by Voices";
        let read = bus("Music", text);
        assert_eq!(read.into, "The game");
        assert_eq!(read.effects.len(), 3);
        assert!(read.effects[1].off && read.effects[2].by == "Voices");
        assert_eq!(read.to_text(), text);
        assert_eq!(bus("A", "1").to_text(), "1");
        // What is left out is as usual.
        assert_eq!(bus("A", "1; reverb").effects, [Unit::new(Effect::Reverb)]);
        for bad in [
            "",
            "loud",
            "9",
            "NaN",
            "1; hum",
            "1; echo a",
            "1; echo 1 0 0 0",
            "1; echo 50",
            "1; into #",
            "1; echo NaN",
        ] {
            assert!(Bus::parse("A", bad).is_err(), "{bad}");
        }
        assert!(Bus::parse("a;b", "1").is_err());
        let many = format!("1{}", "; echo".repeat(MAX_EFFECTS + 1));
        assert!(Bus::parse("A", &many).is_err());
    }

    #[test]
    fn a_bus_goes_into_another_and_a_circle_still_sounds() {
        let mut desk = Desk::new(1000);
        desk.set(&bus("Game", "0.5"));
        desk.set(&bus("Steps", "0.5; into Game"));
        assert!((steady(&mut desk, &["Steps"]) - 0.125).abs() < 1e-5);
        assert!((steady(&mut desk, &["nowhere"]) - 0.5).abs() < 1e-5);
        desk.set(&bus("Game", "0.5; into Steps"));
        assert!((steady(&mut desk, &["Steps"]) - 0.25).abs() < 1e-5);
        desk.set(&bus("Steps", "1; into Steps"));
        assert!((steady(&mut desk, &["Game"]) - 0.25).abs() < 1e-5);
        desk.set(&bus(MASTER, "0.5; into Game"));
        assert!((steady(&mut desk, &["Steps"]) - 0.25).abs() < 1e-5);
        for i in 0..200 {
            desk.set(&bus(&format!("bus {i}"), "1"));
        }
        assert_eq!(desk.channels.len(), MAX_BUSES);
    }

    #[test]
    fn only_what_is_listened_to_is_heard() {
        let mut desk = Desk::new(1000);
        for (name, text) in [("Game", "1"), ("Steps", "1; into Game"), ("Music", "1")] {
            desk.set(&bus(name, text));
        }
        let mut hear = |only: &[&str], muted: &[&str], on: &str| {
            let list = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
            desk.listen(&list(only), &list(muted));
            steady(&mut desk, &[on]) > 0.1
        };
        assert!(hear(&["Steps"], &[], "Steps") && !hear(&["Steps"], &[], "Music"));
        assert!(hear(&["Game"], &[], "Steps") && !hear(&["Game"], &[], "nowhere"));
        assert!(!hear(&[], &["Game"], "Steps") && hear(&[], &["Game"], "Music"));
        assert!(!hear(&[], &[MASTER], "Music") && hear(&[], &[], "nowhere"));
        assert!(hear(&[MASTER], &[], "nowhere"));
    }

    #[test]
    fn music_goes_down_while_someone_speaks() {
        for order in [["Music", "Voices"], ["Voices", "Music"]] {
            let mut desk = Desk::new(1000);
            for name in order {
                let text = match name {
                    "Music" => "1; compressor -40 20 1 50 0 by Voices",
                    _ => "1",
                };
                desk.set(&bus(name, text));
            }
            assert!((steady(&mut desk, &["Music"]) - 0.5).abs() < 1e-3);
            let both = steady(&mut desk, &["Music", "Voices"]);
            assert!((0.5..0.53).contains(&both), "{both}");
            let level = |desk: &Desk, name: &str| {
                let found = desk.levels().find(|(n, _)| *n == name);
                found.unwrap().1[0]
            };
            assert!(level(&desk, "Music") < 0.05 && level(&desk, "Voices") > 0.49);
            assert!((level(&desk, MASTER) - both).abs() < 0.02);
            assert!((steady(&mut desk, &["Music"]) - 0.5).abs() < 1e-2);
        }
    }

    #[test]
    fn a_meter_reads_in_decibels() {
        assert_eq!(meter(0.0, -60.0), 0.0);
        assert_eq!(meter(1.0, -60.0), 1.0);
        assert!((meter(0.5, -60.0) - 0.9).abs() < 0.01);
        assert_eq!(meter(f32::NAN, -60.0), 0.0);
    }
}
