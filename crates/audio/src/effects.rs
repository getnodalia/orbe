// SPDX-License-Identifier: MIT
//! Effects a bus puts on everything that plays on it: filters, echo and reverb.

/// Longest time between two repeats of an echo, in seconds.
const MAX_ECHO: f32 = 2.0;
/// How much of an echo comes back again, and how loud it is under the sound.
const ECHO_FEEDBACK: f32 = 0.4;
const ECHO_LEVEL: f32 = 0.5;
/// Delays of the reverb's combs and of its all-pass stages, in seconds.
const COMBS: [f32; 4] = [0.0297, 0.0371, 0.0411, 0.0437];
const ALL_PASSES: [f32; 2] = [0.005, 0.0017];
/// How much later the right side of the reverb runs, so that it sounds wide.
const SPREAD: f32 = 0.0005;

/// One kind of effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Muffles what is above a frequency. The value is that frequency in hertz.
    LowPass,
    /// Thins out what is below a frequency. The value is that frequency in hertz.
    HighPass,
    /// Repeats the sound, fading. The value is the seconds between repeats, `2` at most.
    Echo,
    /// The sound of a room. The value says how much of it, from `0` to `1`.
    Reverb,
}

impl Effect {
    /// The effect a script calls `name`: `lowpass`, `highpass`, `echo` or `reverb`.
    pub fn named(name: &str) -> Option<Effect> {
        match name {
            "lowpass" => Some(Effect::LowPass),
            "highpass" => Some(Effect::HighPass),
            "echo" => Some(Effect::Echo),
            "reverb" => Some(Effect::Reverb),
            _ => None,
        }
    }
}

/// Very small values are made zero, so that a fading tail does not slow the processor down.
fn settle(v: f32) -> f32 {
    if v.is_finite() && v.abs() > 1e-18 {
        v
    } else {
        0.0
    }
}

/// A second order filter (the usual audio "cookbook" one), for both sides.
struct Filter {
    b: [f32; 3],
    a: [f32; 2],
    state: [[f32; 2]; 2],
}

impl Filter {
    fn new(high: bool, frequency: f32, rate: f32) -> Filter {
        let frequency = frequency.clamp(10.0, rate * 0.45);
        let w = std::f32::consts::TAU * frequency / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / std::f32::consts::SQRT_2;
        let a0 = 1.0 + alpha;
        let side = if high { 1.0 + cos } else { 1.0 - cos };
        let middle = if high { -side } else { side };
        Filter {
            b: [side / 2.0 / a0, middle / a0, side / 2.0 / a0],
            a: [-2.0 * cos / a0, (1.0 - alpha) / a0],
            state: [[0.0; 2]; 2],
        }
    }

    fn process(&mut self, frames: &mut [f32]) {
        let [b0, b1, b2] = self.b;
        let [a1, a2] = self.a;
        for frame in frames.as_chunks_mut::<2>().0 {
            for (sample, z) in frame.iter_mut().zip(self.state.iter_mut()) {
                let [z1, z2] = *z;
                let x = *sample;
                let y = b0 * x + z1;
                *z = [settle(b1 * x - a1 * y + z2), settle(b2 * x - a2 * y)];
                *sample = y;
            }
        }
    }
}

/// A delay line read and then written one value at a time.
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
}

struct Room {
    amount: f32,
    combs: [[Line; 4]; 2],
    passes: [[Line; 2]; 2],
}

impl Room {
    fn new(amount: f32, rate: f32) -> Room {
        let side = |extra: f32| COMBS.map(|d| Line::new(d + extra, rate));
        let pass = |extra: f32| ALL_PASSES.map(|d| Line::new(d + extra, rate));
        Room {
            amount,
            combs: [side(0.0), side(SPREAD)],
            passes: [pass(0.0), pass(SPREAD)],
        }
    }

    fn process(&mut self, frames: &mut [f32]) {
        let feedback = 0.7 + 0.18 * self.amount;
        let wet = 0.6 * self.amount;
        for frame in frames.as_chunks_mut::<2>().0 {
            let sides = self.combs.iter_mut().zip(self.passes.iter_mut());
            for (sample, (combs, passes)) in frame.iter_mut().zip(sides) {
                let dry = *sample;
                let mut tail = 0.0;
                for comb in combs.iter_mut() {
                    tail += comb.tick(|old| dry + old * feedback);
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

/// The effects of one bus, applied in the order filters, echo, reverb.
#[derive(Default)]
pub(crate) struct Chain {
    low: Option<Filter>,
    high: Option<Filter>,
    echo: Option<[Line; 2]>,
    room: Option<Room>,
}

impl Chain {
    /// Puts `effect` on, changes it or, with a value of zero or less, takes it off.
    pub(crate) fn set(&mut self, effect: Effect, value: f32, rate: u32) {
        let on = value.is_finite() && value > 0.0;
        let rate = rate as f32;
        match effect {
            Effect::LowPass => self.low = on.then(|| Filter::new(false, value, rate)),
            Effect::HighPass => self.high = on.then(|| Filter::new(true, value, rate)),
            Effect::Echo => {
                let seconds = value.min(MAX_ECHO);
                self.echo = on.then(|| [Line::new(seconds, rate), Line::new(seconds, rate)]);
            }
            Effect::Reverb => {
                let amount = value.min(1.0);
                match &mut self.room {
                    // Turning it up or down keeps what is still ringing.
                    Some(room) if on => room.amount = amount,
                    _ => self.room = on.then(|| Room::new(amount, rate)),
                }
            }
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.low.is_none() && self.high.is_none() && self.echo.is_none() && self.room.is_none()
    }

    pub(crate) fn process(&mut self, frames: &mut [f32]) {
        if let Some(filter) = &mut self.low {
            filter.process(frames);
        }
        if let Some(filter) = &mut self.high {
            filter.process(frames);
        }
        if let Some(lines) = &mut self.echo {
            for frame in frames.as_chunks_mut::<2>().0 {
                for (sample, line) in frame.iter_mut().zip(lines.iter_mut()) {
                    let dry = *sample;
                    let back = line.tick(|old| dry + old * ECHO_FEEDBACK);
                    *sample = dry + back * ECHO_LEVEL;
                }
            }
        }
        if let Some(room) = &mut self.room {
            room.process(frames);
        }
    }
}
