// SPDX-License-Identifier: MIT
//! Effects a bus puts on everything that plays on it: filters, dynamics, echo, reverb and more.

use std::collections::VecDeque;

/// Longest time between two repeats of an echo, in seconds.
pub(crate) const MAX_ECHO: f32 = 2.0;
/// Delays of the reverb's combs and of its all-pass stages, in seconds.
const COMBS: [f32; 4] = [0.0297, 0.0371, 0.0411, 0.0437];
const ALL_PASSES: [f32; 2] = [0.005, 0.0017];
/// How much later the right side of the reverb runs, so that it sounds wide.
const SPREAD: f32 = 0.0005;
/// How far ahead a limiter looks, in seconds, and so how much later its sound is.
const LOOK_AHEAD: f32 = 0.003;
/// How many decibels around its threshold a compressor takes to come in.
const KNEE: f32 = 6.0;
/// The middle of how late a chorus copies the sound, and how far from it that swings, in seconds.
const CHORUS_DELAY: f32 = 0.015;
const CHORUS_SWING: f32 = 0.008;

/// Most numbers an effect is set with.
pub const MAX_PARAMS: usize = 5;

/// One number an effect is set with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Param {
    /// What scripts and project files call it.
    pub name: &'static str,
    /// The least it can be.
    pub least: f32,
    /// The most it can be.
    pub most: f32,
    /// What it is until it is set.
    pub usual: f32,
    /// What it is measured in: `Hz`, `dB`, `ms`, `s` or nothing.
    pub unit: &'static str,
}

const fn param(name: &'static str, least: f32, most: f32, usual: f32, unit: &'static str) -> Param {
    Param {
        name,
        least,
        most,
        usual,
        unit,
    }
}

/// One kind of effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Muffles what is above a frequency.
    LowPass,
    /// Thins out what is below a frequency.
    HighPass,
    /// Raises or lowers the bass, the middle and the treble.
    Equalizer,
    /// Lowers what is loud, by the sound of the bus itself or of another one.
    Compressor,
    /// Lets nothing be louder than a ceiling.
    Limiter,
    /// Roughens the sound.
    Distortion,
    /// Thickens the sound with a copy that wavers.
    Chorus,
    /// Repeats the sound, fading.
    Echo,
    /// The sound of a room.
    Reverb,
}

impl Effect {
    /// Every kind, in the order they are offered.
    pub const ALL: [Effect; 9] = [
        Effect::LowPass,
        Effect::HighPass,
        Effect::Equalizer,
        Effect::Compressor,
        Effect::Limiter,
        Effect::Distortion,
        Effect::Chorus,
        Effect::Echo,
        Effect::Reverb,
    ];

    /// What scripts and project files call it.
    pub fn name(self) -> &'static str {
        match self {
            Effect::LowPass => "lowpass",
            Effect::HighPass => "highpass",
            Effect::Equalizer => "equalizer",
            Effect::Compressor => "compressor",
            Effect::Limiter => "limiter",
            Effect::Distortion => "distortion",
            Effect::Chorus => "chorus",
            Effect::Echo => "echo",
            Effect::Reverb => "reverb",
        }
    }

    /// The effect called `name`.
    pub fn named(name: &str) -> Option<Effect> {
        Effect::ALL.into_iter().find(|e| e.name() == name)
    }

    /// The numbers it is set with, the one that matters most first.
    pub fn params(self) -> &'static [Param] {
        const LOW: &[Param] = &[
            param("frequency", 20.0, 20_000.0, 1000.0, "Hz"),
            param("resonance", 0.1, 12.0, std::f32::consts::FRAC_1_SQRT_2, ""),
        ];
        const HIGH: &[Param] = &[
            param("frequency", 20.0, 20_000.0, 300.0, "Hz"),
            param("resonance", 0.1, 12.0, std::f32::consts::FRAC_1_SQRT_2, ""),
        ];
        const TONES: &[Param] = &[
            param("bass", -24.0, 24.0, 0.0, "dB"),
            param("middle", -24.0, 24.0, 0.0, "dB"),
            param("treble", -24.0, 24.0, 0.0, "dB"),
        ];
        const SQUEEZE: &[Param] = &[
            param("threshold", -60.0, 0.0, -18.0, "dB"),
            param("ratio", 1.0, 20.0, 4.0, ""),
            param("attack", 0.1, 500.0, 10.0, "ms"),
            param("release", 10.0, 2000.0, 200.0, "ms"),
            param("gain", 0.0, 24.0, 0.0, "dB"),
        ];
        const LIMIT: &[Param] = &[
            param("ceiling", -24.0, 0.0, -1.0, "dB"),
            param("release", 10.0, 1000.0, 100.0, "ms"),
        ];
        const ROUGH: &[Param] = &[
            param("drive", 0.0, 1.0, 0.5, ""),
            param("mix", 0.0, 1.0, 1.0, ""),
        ];
        const WAVER: &[Param] = &[
            param("depth", 0.0, 1.0, 0.5, ""),
            param("rate", 0.05, 10.0, 0.8, "Hz"),
            param("mix", 0.0, 1.0, 0.5, ""),
        ];
        const REPEAT: &[Param] = &[
            param("time", 0.01, MAX_ECHO, 0.3, "s"),
            param("repeats", 0.0, 0.9, 0.4, ""),
            param("mix", 0.0, 1.0, 0.5, ""),
        ];
        const ROOM: &[Param] = &[
            param("mix", 0.0, 1.0, 0.3, ""),
            param("size", 0.0, 1.0, 0.4, ""),
            param("damping", 0.0, 1.0, 0.2, ""),
        ];
        match self {
            Effect::LowPass => LOW,
            Effect::HighPass => HIGH,
            Effect::Equalizer => TONES,
            Effect::Compressor => SQUEEZE,
            Effect::Limiter => LIMIT,
            Effect::Distortion => ROUGH,
            Effect::Chorus => WAVER,
            Effect::Echo => REPEAT,
            Effect::Reverb => ROOM,
        }
    }
}

/// An effect as it is set on a bus.
#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    /// Its kind.
    pub effect: Effect,
    /// Its numbers, in the order of [`Effect::params`]; the rest are zero.
    pub values: [f32; MAX_PARAMS],
    /// Whether it is passed over for now.
    pub off: bool,
    /// The bus whose loudness a compressor goes by; its own when empty.
    pub by: String,
}

impl Unit {
    /// An effect as it is until it is set.
    pub fn new(effect: Effect) -> Unit {
        let mut values = [0.0; MAX_PARAMS];
        for (value, param) in values.iter_mut().zip(effect.params()) {
            *value = param.usual;
        }
        Unit {
            effect,
            values,
            off: false,
            by: String::new(),
        }
    }

    /// The number called `name`.
    pub fn get(&self, name: &str) -> Option<f32> {
        let i = self.effect.params().iter().position(|p| p.name == name)?;
        self.values.get(i).copied()
    }

    /// Sets the number called `name`, kept within its limits. Whether there is one.
    pub fn set(&mut self, name: &str, value: f32) -> bool {
        let params = self.effect.params();
        let Some(i) = params.iter().position(|p| p.name == name) else {
            return false;
        };
        if let (Some(slot), Some(param)) = (self.values.get_mut(i), params.get(i)) {
            if value.is_finite() {
                *slot = value.clamp(param.least, param.most);
            }
        }
        true
    }

    /// The same with every number within its limits.
    fn within_limits(&self) -> [f32; MAX_PARAMS] {
        let mut values = [0.0; MAX_PARAMS];
        let given = self.values.iter().zip(self.effect.params());
        for (value, (given, param)) in values.iter_mut().zip(given) {
            *value = if given.is_finite() {
                given.clamp(param.least, param.most)
            } else {
                param.usual
            };
        }
        values
    }
}

/// How many times louder `db` decibels are.
pub fn from_db(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

/// A loudness in decibels, `-100` at the least.
pub fn to_db(gain: f32) -> f32 {
    20.0 * gain.max(1e-5).log10()
}

/// Very small values are made zero, so that a fading tail does not slow the processor down.
fn settle(v: f32) -> f32 {
    if v.is_finite() && v.abs() > 1e-18 {
        v
    } else {
        0.0
    }
}

/// How much of the way there a value that takes `ms` milliseconds goes in a frame.
fn pace(ms: f32, rate: f32) -> f32 {
    1.0 - (-1000.0 / (ms.max(0.01) * rate)).exp()
}

/// The numbers of a second order filter (the usual audio "cookbook" ones).
#[derive(Clone, Copy)]
struct Tuning {
    b: [f32; 3],
    a: [f32; 2],
}

/// What a second order filter does.
enum Shape {
    Low,
    High,
    /// Raises or lowers what is below, around or above the frequency by some decibels.
    Bass(f32),
    Middle(f32),
    Treble(f32),
}

impl Tuning {
    fn new(shape: Shape, frequency: f32, resonance: f32, rate: f32) -> Tuning {
        let frequency = frequency.min(rate * 0.45);
        let w = std::f32::consts::TAU * frequency / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * resonance);
        let (b, a) = match shape {
            Shape::Low => {
                let side = 1.0 - cos;
                (
                    [side / 2.0, side, side / 2.0],
                    [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
                )
            }
            Shape::High => {
                let side = 1.0 + cos;
                (
                    [side / 2.0, -side, side / 2.0],
                    [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
                )
            }
            Shape::Middle(db) => {
                let g = from_db(db / 2.0);
                (
                    [1.0 + alpha * g, -2.0 * cos, 1.0 - alpha * g],
                    [1.0 + alpha / g, -2.0 * cos, 1.0 - alpha / g],
                )
            }
            Shape::Bass(db) | Shape::Treble(db) => {
                let g = from_db(db / 2.0);
                // A treble shelf is a bass one with the frequencies turned round.
                let turn = if matches!(shape, Shape::Bass(_)) {
                    1.0
                } else {
                    -1.0
                };
                let c = cos * turn;
                let s = 2.0 * g.sqrt() * alpha;
                (
                    [
                        g * ((g + 1.0) - (g - 1.0) * c + s),
                        turn * 2.0 * g * ((g - 1.0) - (g + 1.0) * c),
                        g * ((g + 1.0) - (g - 1.0) * c - s),
                    ],
                    [
                        (g + 1.0) + (g - 1.0) * c + s,
                        turn * -2.0 * ((g - 1.0) + (g + 1.0) * c),
                        (g + 1.0) + (g - 1.0) * c - s,
                    ],
                )
            }
        };
        let [a0, a1, a2] = a;
        Tuning {
            b: b.map(|v| v / a0),
            a: [a1 / a0, a2 / a0],
        }
    }

    /// Filters both sides of `frames`; `state` is what each side holds.
    fn process(&self, state: &mut [[f32; 2]; 2], frames: &mut [f32]) {
        let [b0, b1, b2] = self.b;
        let [a1, a2] = self.a;
        for frame in frames.as_chunks_mut::<2>().0 {
            for (sample, z) in frame.iter_mut().zip(state.iter_mut()) {
                let [z1, z2] = *z;
                let x = *sample;
                let y = b0 * x + z1;
                *z = [settle(b1 * x - a1 * y + z2), settle(b2 * x - a2 * y)];
                *sample = y;
            }
        }
    }
}

/// A delay line.
struct Line {
    buffer: Vec<f32>,
    at: usize,
}

impl Line {
    fn new(seconds: f32, rate: f32) -> Line {
        let length = (seconds * rate).round().max(1.0) as usize;
        Line {
            buffer: vec![0.0; length],
            at: 0,
        }
    }

    /// What went in a whole length ago; `write` makes what goes in now from it.
    fn tick(&mut self, write: impl FnOnce(f32) -> f32) -> f32 {
        let Some(slot) = self.buffer.get_mut(self.at) else {
            return 0.0;
        };
        let old = *slot;
        *slot = settle(write(old));
        self.at = (self.at + 1) % self.buffer.len();
        old
    }

    /// What went in `frames` ago, which need not be a whole number.
    fn ago(&self, frames: f32) -> f32 {
        let length = self.buffer.len();
        let frames = frames.clamp(1.0, (length.max(2) - 1) as f32);
        let whole = frames as usize;
        let part = frames - whole as f32;
        let read = |back: usize| {
            let i = (self.at + length * 2 - back) % length.max(1);
            self.buffer.get(i).copied().unwrap_or(0.0)
        };
        let near = read(whole);
        near + (read(whole + 1) - near) * part
    }
}

struct Room {
    combs: [[(Line, f32); 4]; 2],
    passes: [[Line; 2]; 2],
}

impl Room {
    fn new(rate: f32) -> Room {
        let side = |extra: f32| COMBS.map(|d| (Line::new(d + extra, rate), 0.0));
        let pass = |extra: f32| ALL_PASSES.map(|d| Line::new(d + extra, rate));
        Room {
            combs: [side(0.0), side(SPREAD)],
            passes: [pass(0.0), pass(SPREAD)],
        }
    }

    fn process(&mut self, frames: &mut [f32], [mix, size, damping]: [f32; 3]) {
        let feedback = 0.7 + 0.25 * size;
        let bright = 1.0 - 0.8 * damping;
        let wet = 0.6 * mix;
        for frame in frames.as_chunks_mut::<2>().0 {
            let sides = self.combs.iter_mut().zip(self.passes.iter_mut());
            for (sample, (combs, passes)) in frame.iter_mut().zip(sides) {
                let dry = *sample;
                let mut tail = 0.0;
                for (comb, dull) in combs.iter_mut() {
                    tail += comb.tick(|old| {
                        // Walls take the treble away a little more each time.
                        *dull = settle(*dull + (old - *dull) * bright);
                        dry + *dull * feedback
                    });
                }
                tail /= 4.0;
                for pass in passes.iter_mut() {
                    let into = tail;
                    let old = pass.tick(|old| into + old * 0.5);
                    tail = old - into * 0.5;
                }
                *sample = dry + tail * wet;
            }
        }
    }
}

/// Looks a little ahead, so that the sound is already lower when what is too loud comes.
struct Guard {
    late: [Line; 2],
    ahead: usize,
    /// The least of the gains wanted in the frames ahead, oldest first, by their number.
    least: VecDeque<(u64, f32)>,
    frame: u64,
    held: f32,
    /// The gains of the last frames, whose mean is the one applied, and their sum.
    mean: Line,
}

impl Guard {
    fn new(rate: f32) -> Guard {
        let late = || Line::new(LOOK_AHEAD, rate);
        let mut mean = late();
        mean.buffer.fill(1.0);
        Guard {
            late: [late(), late()],
            ahead: mean.buffer.len(),
            least: VecDeque::new(),
            frame: 0,
            held: 1.0,
            mean,
        }
    }

    fn process(&mut self, frames: &mut [f32], ceiling: f32, release: f32) {
        let mut sum: f64 = self.mean.buffer.iter().map(|g| f64::from(*g)).sum();
        for frame in frames.as_chunks_mut::<2>().0 {
            let peak = frame.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            let wanted = if peak > ceiling { ceiling / peak } else { 1.0 };
            while self.least.back().is_some_and(|(_, g)| *g >= wanted) {
                self.least.pop_back();
            }
            self.least.push_back((self.frame, wanted));
            let first = self.frame.saturating_sub(self.ahead as u64);
            while self.least.front().is_some_and(|(at, _)| *at < first) {
                self.least.pop_front();
            }
            self.frame += 1;
            let least = self.least.front().map_or(1.0, |(_, g)| *g);
            self.held = least.min(self.held + (1.0 - self.held) * release);
            let held = self.held;
            sum += f64::from(held) - f64::from(self.mean.tick(|_| held));
            let gain = (sum / self.ahead as f64) as f32;
            for (sample, line) in frame.iter_mut().zip(self.late.iter_mut()) {
                let now = *sample;
                *sample = (line.tick(|_| now) * gain).clamp(-ceiling, ceiling);
            }
        }
    }
}

/// What an effect keeps between two stretches of sound.
enum Kept {
    Filter(Tuning, [[f32; 2]; 2]),
    Tones([(Tuning, [[f32; 2]; 2]); 3]),
    /// How many decibels a compressor takes away now.
    Squeeze(f32),
    Limit(Box<Guard>),
    Rough,
    Waver([Line; 2], f32),
    Echo([Line; 2]),
    Room(Box<Room>),
}

/// An effect at work.
pub(crate) struct Working {
    unit: Unit,
    values: [f32; MAX_PARAMS],
    kept: Kept,
    rate: f32,
}

impl Working {
    pub(crate) fn new(unit: &Unit, rate: u32) -> Working {
        let rate = rate as f32;
        let flat = Tuning {
            b: [1.0, 0.0, 0.0],
            a: [0.0; 2],
        };
        let kept = match unit.effect {
            Effect::LowPass | Effect::HighPass => Kept::Filter(flat, [[0.0; 2]; 2]),
            Effect::Equalizer => Kept::Tones([(flat, [[0.0; 2]; 2]); 3]),
            Effect::Compressor => Kept::Squeeze(0.0),
            Effect::Limiter => Kept::Limit(Box::new(Guard::new(rate))),
            Effect::Distortion => Kept::Rough,
            Effect::Chorus => {
                let line = || Line::new(CHORUS_DELAY + CHORUS_SWING + 0.002, rate);
                Kept::Waver([line(), line()], 0.0)
            }
            Effect::Echo => {
                let line = || Line::new(MAX_ECHO + 0.01, rate);
                Kept::Echo([line(), line()])
            }
            Effect::Reverb => Kept::Room(Box::new(Room::new(rate))),
        };
        let mut working = Working {
            unit: unit.clone(),
            values: unit.within_limits(),
            kept,
            rate,
        };
        working.tune();
        working
    }

    /// Whether this is the same effect, only set in another way.
    pub(crate) fn is(&self, unit: &Unit) -> bool {
        self.unit.effect == unit.effect
    }

    /// Sets it in another way; what is still ringing goes on.
    pub(crate) fn set(&mut self, unit: &Unit) {
        if self.unit != *unit {
            self.unit = unit.clone();
            self.values = unit.within_limits();
            self.tune();
        }
    }

    /// The bus whose loudness this goes by.
    pub(crate) fn by(&self) -> &str {
        &self.unit.by
    }

    fn tune(&mut self) {
        let [a, b, c, ..] = self.values;
        let rate = self.rate;
        match &mut self.kept {
            Kept::Filter(tuning, _) => {
                let shape = if self.unit.effect == Effect::LowPass {
                    Shape::Low
                } else {
                    Shape::High
                };
                *tuning = Tuning::new(shape, a, b, rate);
            }
            Kept::Tones([bass, middle, treble]) => {
                let q = std::f32::consts::FRAC_1_SQRT_2;
                bass.0 = Tuning::new(Shape::Bass(a), 200.0, q, rate);
                middle.0 = Tuning::new(Shape::Middle(b), 1000.0, q, rate);
                treble.0 = Tuning::new(Shape::Treble(c), 5000.0, q, rate);
            }
            _ => {}
        }
    }

    /// Works on `frames`; a compressor goes by `other` when that is given.
    pub(crate) fn process(&mut self, frames: &mut [f32], other: Option<&[f32]>) {
        if self.unit.off {
            return;
        }
        let [a, b, c, d, e] = self.values;
        let rate = self.rate;
        match &mut self.kept {
            Kept::Filter(tuning, state) => tuning.process(state, frames),
            Kept::Tones(bands) => {
                for (tuning, state) in bands {
                    tuning.process(state, frames);
                }
            }
            Kept::Squeeze(down) => {
                let (attack, release) = (pace(c, rate), pace(d, rate));
                let mut others = other.map(|o| o.as_chunks::<2>().0.iter());
                for frame in frames.as_chunks_mut::<2>().0 {
                    let heard = match &mut others {
                        Some(others) => others.next().copied().unwrap_or_default(),
                        None => *frame,
                    };
                    let loud = to_db(heard.iter().fold(0.0f32, |m, s| m.max(s.abs())));
                    let over = loud - a;
                    let less = 1.0 - 1.0 / b;
                    let wanted = if over <= -KNEE / 2.0 {
                        0.0
                    } else if over >= KNEE / 2.0 {
                        over * less
                    } else {
                        let into = over + KNEE / 2.0;
                        less * into * into / (2.0 * KNEE)
                    };
                    let speed = if wanted > *down { attack } else { release };
                    *down = settle(*down + (wanted - *down) * speed);
                    let gain = from_db(e - *down);
                    for sample in frame {
                        *sample *= gain;
                    }
                }
            }
            Kept::Limit(guard) => guard.process(frames, from_db(a), pace(b, rate)),
            Kept::Rough => {
                let push = 1.0 + a * a * 40.0;
                // As loud at half of the full height as it was.
                let back = 0.5 / (0.5 * push).tanh();
                for sample in frames {
                    let rough = (*sample * push).tanh() * back;
                    *sample += (rough - *sample) * b;
                }
            }
            Kept::Waver(lines, turn) => {
                let step = std::f32::consts::TAU * b / rate;
                for frame in frames.as_chunks_mut::<2>().0 {
                    *turn = (*turn + step) % std::f32::consts::TAU;
                    let swings = [turn.sin(), turn.cos()];
                    for ((sample, line), swing) in
                        frame.iter_mut().zip(lines.iter_mut()).zip(swings)
                    {
                        let dry = *sample;
                        line.tick(|_| dry);
                        let late = line.ago((CHORUS_DELAY + CHORUS_SWING * a * swing) * rate);
                        *sample = dry * (1.0 - c / 2.0) + late * c / 2.0;
                    }
                }
            }
            Kept::Echo(lines) => {
                for frame in frames.as_chunks_mut::<2>().0 {
                    for (sample, line) in frame.iter_mut().zip(lines.iter_mut()) {
                        let dry = *sample;
                        let back = line.ago(a * rate);
                        line.tick(|_| dry + back * b);
                        *sample = dry + back * c;
                    }
                }
            }
            Kept::Room(room) => room.process(frames, [a, b, c]),
        }
    }
}
