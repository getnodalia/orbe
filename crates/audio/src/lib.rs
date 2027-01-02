// SPDX-License-Identifier: MIT
//! Orbe's audio layer: sound data, WAV, Ogg Vorbis and MP3 decoders and a deterministic software mixer.
//!
//! This crate never touches a sound device. [`Mixer::mix`] fills a buffer of interleaved stereo
//! `f32` frames, and a platform backend hands that buffer to the operating system. Because mixing
//! is a pure function of the mixer's state, it is testable and reproducible.
//!
//! Sound files are hostile input: [`Sound::decode`] bounds every size it reads and returns an
//! error instead of panicking.

mod buses;
mod effects;
mod mp3;
mod ogg;
mod vorbis;

use std::fmt;

/// Most frames a decoded sound may hold (about 54 minutes at 48 kHz).
pub const MAX_FRAMES: usize = 48_000 * 60 * 54;
/// Most voices a mixer may play at once.
pub const MAX_VOICES: usize = 256;

/// Why a sound could not be decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioError {
    /// The data is not the format it claims to be or is cut short.
    Malformed(&'static str),
    /// The encoding is valid but not supported.
    Unsupported(&'static str),
    /// The sound is longer than [`MAX_FRAMES`].
    TooLong,
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AudioError::Malformed(m) => write!(f, "malformed sound file: {m}"),
            AudioError::Unsupported(m) => write!(f, "unsupported sound file: {m}"),
            AudioError::TooLong => write!(f, "sound is too long"),
        }
    }
}

impl std::error::Error for AudioError {}

/// A decoded sound: mono or stereo samples in `-1.0..=1.0`.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    sample_rate: u32,
    channels: u8,
    samples: Vec<f32>,
}

impl Sound {
    /// Builds a sound from interleaved samples. `channels` must be 1 or 2, `sample_rate` above
    /// zero, and the sample count a whole number of frames within [`MAX_FRAMES`].
    pub fn new(sample_rate: u32, channels: u8, samples: Vec<f32>) -> Option<Sound> {
        if sample_rate == 0 || !(1..=2).contains(&channels) {
            return None;
        }
        let ch = usize::from(channels);
        if !samples.len().is_multiple_of(ch) || samples.len() / ch > MAX_FRAMES {
            return None;
        }
        Some(Sound {
            sample_rate,
            channels,
            samples,
        })
    }

    /// Samples per second per channel.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// 1 for mono, 2 for stereo.
    pub fn channels(&self) -> u8 {
        self.channels
    }

    /// Number of frames (one sample per channel each).
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels)
    }

    /// Length in seconds.
    pub fn duration(&self) -> f64 {
        self.frames() as f64 / f64::from(self.sample_rate)
    }

    fn frame(&self, index: usize) -> (f32, f32) {
        let ch = usize::from(self.channels);
        let base = index * ch;
        let l = self.samples.get(base).copied().unwrap_or(0.0);
        let r = if ch == 2 {
            self.samples.get(base + 1).copied().unwrap_or(0.0)
        } else {
            l
        };
        (l, r)
    }

    /// Decodes a WAV, Ogg Vorbis or MP3 file, told apart by how it starts.
    pub fn decode(data: &[u8]) -> Result<Sound, AudioError> {
        if data.starts_with(b"OggS") {
            vorbis::decode(data)
        } else if mp3::looks_like(data) {
            mp3::decode(data)
        } else {
            Sound::from_wav(data)
        }
    }

    /// Decodes a RIFF/WAVE file: PCM 8, 16, 24 or 32 bit and IEEE float 32 bit, mono or stereo.
    pub fn from_wav(data: &[u8]) -> Result<Sound, AudioError> {
        if data.get(0..4) != Some(b"RIFF") || data.get(8..12) != Some(b"WAVE") {
            return Err(AudioError::Malformed("missing RIFF/WAVE header"));
        }
        let mut pos = 12usize;
        let mut fmt: Option<(u16, u16, u32, u16)> = None;
        let mut pcm: Option<&[u8]> = None;
        while let Some(header) = data.get(pos..pos.saturating_add(8)) {
            let id = header.get(0..4).unwrap_or(&[]);
            let size = u32_at(header, 4) as usize;
            let body_start = pos + 8;
            let body_end = body_start.saturating_add(size).min(data.len());
            let body = data.get(body_start..body_end).unwrap_or(&[]);
            if id == b"fmt " {
                if body.len() < 16 {
                    return Err(AudioError::Malformed("fmt chunk too short"));
                }
                fmt = Some((
                    u16_at(body, 0),
                    u16_at(body, 2),
                    u32_at(body, 4),
                    u16_at(body, 14),
                ));
            } else if id == b"data" {
                pcm = Some(body);
            }
            // Chunks are padded to an even size.
            pos = match body_start
                .checked_add(size)
                .and_then(|p| p.checked_add(size & 1))
            {
                Some(p) => p,
                None => break,
            };
        }
        let (format, channels, rate, bits) =
            fmt.ok_or(AudioError::Malformed("missing fmt chunk"))?;
        let pcm = pcm.ok_or(AudioError::Malformed("missing data chunk"))?;
        if !(1..=2).contains(&channels) {
            return Err(AudioError::Unsupported("only mono and stereo"));
        }
        if rate == 0 {
            return Err(AudioError::Malformed("zero sample rate"));
        }
        let bytes = usize::from(bits / 8);
        let is_float = format == 3;
        match (format, bits) {
            (1, 8) | (1, 16) | (1, 24) | (1, 32) | (3, 32) => {}
            _ => return Err(AudioError::Unsupported("encoding")),
        }
        let count = pcm.len() / bytes;
        let count = count - count % usize::from(channels);
        if count / usize::from(channels) > MAX_FRAMES {
            return Err(AudioError::TooLong);
        }
        let mut samples = Vec::with_capacity(count);
        for chunk in pcm.chunks_exact(bytes).take(count) {
            samples.push(decode_sample(chunk, bits, is_float));
        }
        Sound::new(rate, channels as u8, samples).ok_or(AudioError::Malformed("bad layout"))
    }
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    let lo = b.get(i).copied().unwrap_or(0);
    let hi = b.get(i + 1).copied().unwrap_or(0);
    u16::from_le_bytes([lo, hi])
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    let g = |k: usize| b.get(i + k).copied().unwrap_or(0);
    u32::from_le_bytes([g(0), g(1), g(2), g(3)])
}

fn decode_sample(c: &[u8], bits: u16, is_float: bool) -> f32 {
    let g = |k: usize| c.get(k).copied().unwrap_or(0);
    let v = match bits {
        8 => (f32::from(g(0)) - 128.0) / 128.0,
        16 => f32::from(i16::from_le_bytes([g(0), g(1)])) / 32768.0,
        24 => {
            let raw = i32::from_le_bytes([0, g(0), g(1), g(2)]) >> 8;
            raw as f32 / 8_388_608.0
        }
        _ if is_float => f32::from_le_bytes([g(0), g(1), g(2), g(3)]),
        _ => i32::from_le_bytes([g(0), g(1), g(2), g(3)]) as f32 / 2_147_483_648.0,
    };
    if v.is_finite() {
        v.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

pub use buses::{meter, Bus, MASTER, MAX_EFFECTS, MAX_VOLUME};
pub use effects::{from_db, to_db, Effect, Param, Unit, MAX_PARAMS};

/// Identifies a playing voice. Ids are never reused within one [`Mixer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VoiceId(u64);

/// How a voice is heard, all of which can change while it plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    /// Loudness, `1` as recorded; from `0` to `4`.
    pub volume: f32,
    /// From `-1` (left) to `1` (right).
    pub pan: f32,
    /// How fast it plays, and so how high: `1` as recorded; from `0.01` to `16`.
    pub pitch: f32,
    /// How much of its brightness something in between takes away, from `0` to `1`.
    pub muffle: f32,
}

impl Default for Heard {
    fn default() -> Heard {
        Heard {
            volume: 1.0,
            pan: 0.0,
            pitch: 1.0,
            muffle: 0.0,
        }
    }
}

impl Heard {
    /// The same within the limits, and with what is not a number as recorded.
    fn within_limits(self) -> Heard {
        Heard {
            volume: finite_or(self.volume, 1.0).clamp(0.0, 4.0),
            pan: finite_or(self.pan, 0.0).clamp(-1.0, 1.0),
            pitch: finite_or(self.pitch, 1.0).clamp(0.01, 16.0),
            muffle: finite_or(self.muffle, 0.0).clamp(0.0, 1.0),
        }
    }

    /// How loud each side is, with equal power wherever it stands.
    fn sides(&self) -> [f32; 2] {
        let angle = (f64::from(self.pan) + 1.0) * std::f64::consts::FRAC_PI_4;
        [
            (angle.cos() as f32) * self.volume,
            (angle.sin() as f32) * self.volume,
        ]
    }
}

/// The shortest a sound takes to go quiet when it is stopped, in seconds: cut at once it clicks.
const SHORTEST_FADE: f32 = 0.01;
/// What is still heard of a sound that is muffled in full, in hertz, and of one that is not.
const MUFFLED: f32 = 350.0;
const CLEAR: f32 = 20_000.0;

struct Voice {
    id: VoiceId,
    sound: std::sync::Arc<Sound>,
    /// Position in source frames.
    position: f64,
    /// How it was heard at the end of the last block, and how it is to be at the end of the next.
    was: Heard,
    heard: Heard,
    /// How far it has faded in or not yet out, from 0 to 1, and how much that changes a frame.
    level: f32,
    fading: f32,
    /// What the muffling filter of each side holds.
    dull: [f32; 2],
    looping: bool,
    bus: String,
    /// What the caller calls this voice, to hold it by.
    tag: String,
}

/// Mixes voices into interleaved stereo `f32` frames at a fixed output rate.
pub struct Mixer {
    sample_rate: u32,
    next_id: u64,
    voices: Vec<Voice>,
    held: std::collections::BTreeSet<String>,
    desk: buses::Desk,
    /// Frames of silence mixed since the last voice ended, while effects may still ring.
    quiet: usize,
}

impl Mixer {
    /// A mixer producing audio at `sample_rate`, or `None` when that is zero.
    pub fn new(sample_rate: u32) -> Option<Mixer> {
        if sample_rate == 0 {
            return None;
        }
        Some(Mixer {
            sample_rate,
            next_id: 0,
            voices: Vec::new(),
            held: std::collections::BTreeSet::new(),
            desk: buses::Desk::new(sample_rate),
            quiet: 0,
        })
    }

    /// Sets a bus, new or not: every voice on it, playing or to come, goes through its effects
    /// and its volume and on into the bus it says. All of them end up in [`MASTER`]. Its volume is
    /// reached along the next block, and what an effect it had already is still ringing goes on.
    pub fn set_bus(&mut self, bus: &Bus) {
        self.desk.set(bus);
    }

    /// Lets only the buses in `only` be heard, with what goes into them, or all of them when it
    /// is empty; those in `muted` are not heard either way.
    pub fn listen(&mut self, only: &[String], muted: &[String]) {
        self.desk.listen(only, muted);
    }

    /// How loud the left and the right of each bus got in the last block, `1` being full.
    pub fn levels(&self) -> impl Iterator<Item = (&str, [f32; 2])> {
        self.desk.levels()
    }

    /// Whether there is nothing left to hear: no voice plays and what the effects were still
    /// ringing has faded for longer than the longest echo.
    pub fn is_idle(&self) -> bool {
        let long_enough = self.sample_rate as usize * 21 / 10;
        self.voices.is_empty() && (!self.desk.has_effects() || self.quiet >= long_enough)
    }

    /// Puts a playing voice on the bus `name`.
    pub fn route(&mut self, id: VoiceId, name: &str) {
        if let Some(voice) = self.voices.iter_mut().find(|v| v.id == id) {
            voice.bus = name.to_string();
            self.desk.join(name);
        }
    }

    /// Names a playing voice, so it can be held by [`Mixer::hold`].
    pub fn tag(&mut self, id: VoiceId, tag: &str) {
        if let Some(voice) = self.voices.iter_mut().find(|v| v.id == id) {
            voice.tag = tag.to_string();
        }
    }

    /// Holds the voices with these tags, now and later, where they are: they make no sound and do
    /// not move on until a later call leaves their tag out.
    pub fn hold(&mut self, tags: &[String]) {
        self.held = tags.iter().filter(|t| !t.is_empty()).cloned().collect();
    }

    /// Number of voices currently playing.
    pub fn voice_count(&self) -> usize {
        self.voices.len()
    }

    /// Starts a sound, heard as `heard` says within its limits; what is not a number falls back
    /// to the default. Returns `None` when [`MAX_VOICES`] are already playing.
    pub fn play(
        &mut self,
        sound: std::sync::Arc<Sound>,
        heard: Heard,
        looping: bool,
    ) -> Option<VoiceId> {
        if self.voices.len() >= MAX_VOICES {
            return None;
        }
        let id = VoiceId(self.next_id);
        self.next_id += 1;
        let heard = heard.within_limits();
        self.voices.push(Voice {
            id,
            sound,
            position: 0.0,
            was: heard,
            heard,
            level: 1.0,
            fading: 0.0,
            dull: [0.0; 2],
            looping,
            bus: String::new(),
            tag: String::new(),
        });
        Some(id)
    }

    /// Changes how a playing voice is heard. It goes there along the next block, so that nothing
    /// clicks.
    pub fn change(&mut self, id: VoiceId, heard: Heard) {
        if let Some(voice) = self.voices.iter_mut().find(|v| v.id == id) {
            voice.heard = heard.within_limits();
        }
    }

    /// Makes a voice start from silence and be heard in full after `seconds`.
    pub fn fade_in(&mut self, id: VoiceId, seconds: f32) {
        let rate = self.sample_rate as f32;
        if let Some(voice) = self.voices.iter_mut().find(|v| v.id == id) {
            if seconds.is_finite() && seconds > 0.0 {
                voice.level = 0.0;
                voice.fading = 1.0 / (seconds * rate);
            }
        }
    }

    /// Lets a voice go quiet along `seconds` and stops it then; one that is held stops at once.
    pub fn fade_out(&mut self, id: VoiceId, seconds: f32) {
        let seconds = finite_or(seconds, 0.0).max(SHORTEST_FADE);
        let step = 1.0 / (seconds * self.sample_rate as f32);
        let held = &self.held;
        self.voices.retain_mut(|v| {
            if v.id == id {
                v.fading = -step;
            }
            v.id != id || !held.contains(&v.tag)
        });
    }

    /// Stops one voice. Returns whether it was playing.
    pub fn stop(&mut self, id: VoiceId) -> bool {
        let before = self.voices.len();
        self.voices.retain(|v| v.id != id);
        self.voices.len() != before
    }

    /// Whether a voice is still playing.
    pub fn is_playing(&self, id: VoiceId) -> bool {
        self.voices.iter().any(|v| v.id == id)
    }

    /// Fills `out` with interleaved stereo frames (any odd trailing sample is zeroed), advances
    /// every voice and drops the ones that finished.
    pub fn mix(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        self.desk.begin(out.len());
        for voice in &mut self.voices {
            if !self.held.contains(&voice.tag) {
                let place = self.desk.place(&voice.bus);
                render(voice, place, self.sample_rate);
            }
        }
        self.desk.finish(out);
        self.voices.retain(|v| {
            let more = v.looping && v.sound.frames() > 0 || v.position < v.sound.frames() as f64;
            more && !(v.fading < 0.0 && v.level <= 0.0)
        });
        for s in out.iter_mut() {
            *s = s.clamp(-1.0, 1.0);
        }
        if self.voices.is_empty() && out.iter().all(|s| s.abs() < 1e-4) {
            self.quiet = self.quiet.saturating_add(out.len() / 2);
        } else {
            self.quiet = 0;
        }
    }
}

/// Adds one voice to `out` and moves it on.
fn render(voice: &mut Voice, out: &mut [f32], rate: u32) {
    let frames = voice.sound.frames();
    if frames == 0 {
        voice.position = f64::INFINITY;
        return;
    }
    let (was, heard) = (voice.was, voice.heard);
    voice.was = heard;
    // Everything goes from how it was to how it is to be along the block.
    let part = 1.0 / (out.len() / 2).max(1) as f32;
    let speed = f64::from(voice.sound.sample_rate()) / f64::from(rate);
    let mut step = f64::from(was.pitch) * speed;
    let quicker = f64::from(heard.pitch - was.pitch) * speed * f64::from(part);
    let [mut gl, mut gr] = was.sides();
    let [tl, tr] = heard.sides();
    let (dl, dr) = ((tl - gl) * part, (tr - gr) * part);
    // One filter for the block, as what stands in between changes slowly.
    let cut = CLEAR * (MUFFLED / CLEAR).powf(heard.muffle);
    let open = 1.0 - (-std::f32::consts::TAU * cut / rate as f32).exp();
    let muffled = heard.muffle > 0.0;
    for frame in out.as_chunks_mut::<2>().0 {
        if voice.position >= frames as f64 {
            if voice.looping {
                voice.position %= frames as f64;
            } else {
                break;
            }
        }
        let i = voice.position as usize;
        let t = (voice.position - i as f64) as f32;
        let (l0, r0) = voice.sound.frame(i);
        let next = if i + 1 < frames {
            i + 1
        } else if voice.looping {
            0
        } else {
            i
        };
        let (l1, r1) = voice.sound.frame(next);
        let mut l = l0 + (l1 - l0) * t;
        let mut r = r0 + (r1 - r0) * t;
        let [hl, hr] = &mut voice.dull;
        if muffled {
            *hl += (l - *hl) * open;
            *hr += (r - *hr) * open;
            (l, r) = (*hl, *hr);
        } else {
            (*hl, *hr) = (l, r);
        }
        let [fl, fr] = frame;
        *fl += l * gl * voice.level;
        *fr += r * gr * voice.level;
        voice.position += step;
        step += quicker;
        gl += dl;
        gr += dr;
        if voice.fading != 0.0 {
            voice.level = (voice.level + voice.fading).clamp(0.0, 1.0);
        }
    }
}

fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(volume: f32, pan: f32, pitch: f32) -> Heard {
        Heard {
            volume,
            pan,
            pitch,
            muffle: 0.0,
        }
    }

    fn steady(frames: usize) -> Arc<Sound> {
        Arc::new(Sound::new(1000, 1, vec![0.5; frames]).unwrap())
    }

    #[test]
    fn a_change_is_reached_along_a_block_without_a_jump() {
        let mut m = Mixer::new(1000).unwrap();
        let id = m.play(steady(4000), at(1.0, -1.0, 1.0), true).unwrap();
        let mut out = vec![0.0; 200];
        m.mix(&mut out);
        m.change(id, at(0.0, -1.0, 1.0));
        m.mix(&mut out);
        let left: Vec<f32> = out.iter().step_by(2).copied().collect();
        assert!((left[0] - 0.5).abs() < 1e-3 && left[99] < 0.01, "{left:?}");
        assert!(left.windows(2).all(|w| (w[0] - w[1]).abs() < 0.006));
        m.change(id, at(f32::NAN, f32::NAN, f32::NAN));
        m.mix(&mut out);
        m.mix(&mut out);
        assert!((out[0] - 0.5 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3);
    }

    #[test]
    fn a_higher_pitch_ends_the_sound_sooner_while_it_plays() {
        let mut m = Mixer::new(1000).unwrap();
        let id = m.play(steady(400), at(1.0, 0.0, 1.0), false).unwrap();
        let mut out = vec![0.0; 200];
        m.mix(&mut out);
        m.change(id, at(1.0, 0.0, 2.0));
        m.mix(&mut out);
        assert!(m.is_playing(id));
        m.mix(&mut out);
        assert!(!m.is_playing(id));
    }

    #[test]
    fn a_sound_fades_in_and_out_and_then_it_is_over() {
        let mut m = Mixer::new(1000).unwrap();
        let id = m.play(steady(4000), at(1.0, -1.0, 1.0), true).unwrap();
        m.fade_in(id, 0.1);
        let mut out = vec![0.0; 200];
        m.mix(&mut out);
        assert!(out[0] == 0.0 && (out[100] - 0.25).abs() < 0.01);
        m.mix(&mut out);
        assert!((out[0] - 0.5).abs() < 1e-3);
        m.fade_out(id, 0.15);
        m.mix(&mut out);
        assert!(m.is_playing(id) && out[198] < 0.2);
        m.mix(&mut out);
        assert!(!m.is_playing(id) && out[198] == 0.0);
        // A held one has nothing to be heard fading.
        let id = m.play(steady(4000), at(1.0, 0.0, 1.0), true).unwrap();
        m.tag(id, "Music");
        m.hold(&["Music".to_string()]);
        m.fade_out(id, f32::NAN);
        assert!(!m.is_playing(id));
    }

    #[test]
    fn a_muffled_sound_keeps_its_lows_and_loses_its_highs() {
        let heard = |frequency: f32, muffle: f32| {
            let samples = (0..8000)
                .map(|i| (std::f32::consts::TAU * frequency * i as f32 / 8000.0).sin() * 0.5)
                .collect();
            let sound = Arc::new(Sound::new(8000, 1, samples).unwrap());
            let mut m = Mixer::new(8000).unwrap();
            let heard = Heard {
                muffle,
                ..Heard::default()
            };
            m.play(sound, heard, false).unwrap();
            let mut out = vec![0.0; 8000];
            m.mix(&mut out);
            power(&out)
        };
        assert!(heard(3000.0, 1.0) < heard(3000.0, 0.0) * 0.1);
        assert!(heard(60.0, 1.0) > heard(60.0, 0.0) * 0.9);
        assert!(heard(3000.0, 0.5) < heard(3000.0, 0.0));
    }
    use std::sync::Arc;

    fn wav16(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let mut v = Vec::new();
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&(36 + data_len).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&channels.to_le_bytes());
        v.extend_from_slice(&rate.to_le_bytes());
        v.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
        v.extend_from_slice(&(channels * 2).to_le_bytes());
        v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&data_len.to_le_bytes());
        for s in samples {
            v.extend_from_slice(&s.to_le_bytes());
        }
        v
    }

    #[test]
    fn decodes_pcm16() {
        let s = Sound::from_wav(&wav16(8000, 1, &[0, 16384, -32768])).unwrap();
        assert_eq!(s.sample_rate(), 8000);
        assert_eq!(s.frames(), 3);
        assert_eq!(s.frame(1), (0.5, 0.5));
        assert_eq!(s.frame(2), (-1.0, -1.0));
    }

    #[test]
    fn rejects_garbage_and_truncation_without_panicking() {
        assert!(Sound::from_wav(b"").is_err());
        assert!(Sound::from_wav(b"RIFFxxxxWAVE").is_err());
        let good = wav16(8000, 2, &[1, 2, 3, 4]);
        for n in 0..good.len() {
            let _ = Sound::from_wav(&good[..n]);
        }
        // A data chunk that claims far more than the file holds is clamped, not trusted.
        let mut lie = good.clone();
        lie[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Sound::from_wav(&lie).is_ok());
    }

    #[test]
    fn rejects_unsupported_encodings() {
        let mut w = wav16(8000, 1, &[0, 0]);
        w[20] = 2; // ADPCM
        assert_eq!(
            Sound::from_wav(&w),
            Err(AudioError::Unsupported("encoding"))
        );
    }

    #[test]
    fn mixes_and_finishes() {
        let sound = Arc::new(Sound::new(10, 1, vec![0.5; 10]).unwrap());
        let mut m = Mixer::new(10).unwrap();
        let id = m.play(sound, at(1.0, 0.0, 1.0), false).unwrap();
        let mut out = vec![0.0; 8];
        m.mix(&mut out);
        assert!(out.iter().all(|s| *s > 0.0));
        assert!(m.is_playing(id));
        m.mix(&mut out);
        m.mix(&mut out);
        assert!(!m.is_playing(id));
        assert_eq!(m.voice_count(), 0);
    }

    #[test]
    fn pan_moves_sound_between_channels() {
        let sound = Arc::new(Sound::new(10, 1, vec![1.0; 10]).unwrap());
        let mut m = Mixer::new(10).unwrap();
        m.play(sound, at(1.0, -1.0, 1.0), true);
        let mut out = vec![0.0; 4];
        m.mix(&mut out);
        assert!(out[0] > 0.99 && out[1].abs() < 1e-6);
    }

    #[test]
    fn looping_wraps_and_hostile_values_are_sanitised() {
        let sound = Arc::new(Sound::new(4, 1, vec![0.25; 4]).unwrap());
        let mut m = Mixer::new(4).unwrap();
        let id = m
            .play(sound, at(f32::NAN, f32::INFINITY, -5.0), true)
            .unwrap();
        let mut out = vec![0.0; 64];
        m.mix(&mut out);
        assert!(m.is_playing(id));
        assert!(out.iter().all(|s| s.is_finite()));
        assert!(m.stop(id));
        assert!(!m.stop(id));
    }

    #[test]
    fn voice_cap_is_enforced() {
        let sound = Arc::new(Sound::new(10, 1, vec![0.0; 10]).unwrap());
        let mut m = Mixer::new(10).unwrap();
        for _ in 0..MAX_VOICES {
            assert!(m.play(sound.clone(), at(1.0, 0.0, 1.0), true).is_some());
        }
        assert!(m.play(sound, at(1.0, 0.0, 1.0), true).is_none());
    }

    #[test]
    fn a_bus_scales_the_sounds_on_it_while_they_play() {
        let sound = Arc::new(Sound::new(10, 1, vec![0.5; 100]).unwrap());
        let mut mixer = Mixer::new(10).unwrap();
        let music = mixer.play(sound, at(1.0, -1.0, 1.0), true).unwrap();
        mixer.route(music, "Music");
        let mut out = [0.0; 2];
        mixer.mix(&mut out);
        assert!((out[0] - 0.5).abs() < 1e-6, "{out:?}");
        let mut music = Bus::new("Music");
        music.volume = 0.5;
        mixer.set_bus(&music);
        mixer.mix(&mut out);
        assert!((out[0] - 0.25).abs() < 1e-6, "{out:?}");
        let mut all = Bus::new(MASTER);
        all.volume = 0.0;
        mixer.set_bus(&all);
        mixer.mix(&mut out);
        assert_eq!(out, [0.0, 0.0]);
    }

    #[test]
    fn a_bus_nobody_has_set_is_there_once_something_plays_on_it() {
        let sound = Arc::new(Sound::new(10, 1, vec![0.5; 100]).unwrap());
        let mut mixer = Mixer::new(10).unwrap();
        let steps = mixer.play(sound, at(1.0, 0.0, 1.0), true).unwrap();
        mixer.route(steps, "Steps");
        let mut out = [0.0; 2];
        mixer.mix(&mut out);
        assert!(mixer
            .levels()
            .any(|(name, peak)| name == "Steps" && peak[0] > 0.1));
        mixer.listen(&[], &["Steps".to_string()]);
        mixer.mix(&mut out);
        mixer.mix(&mut out);
        assert_eq!(out, [0.0, 0.0]);
    }

    /// A tenth of a second of a tone, then the mixer's output for `seconds` of it.
    fn tone(frequency: f32, bus: Option<(&str, &str)>, seconds: f32) -> Vec<f32> {
        tone_at(8000, frequency, bus, seconds)
    }

    fn tone_at(rate: u32, frequency: f32, bus: Option<(&str, &str)>, seconds: f32) -> Vec<f32> {
        let samples: Vec<f32> = (0..rate / 10)
            .map(|i| (std::f32::consts::TAU * frequency * i as f32 / rate as f32).sin() * 0.5)
            .collect();
        let sound = Arc::new(Sound::new(rate, 1, samples).unwrap());
        let mut mixer = Mixer::new(rate).unwrap();
        if let Some((name, effect)) = bus {
            mixer.set_bus(&Bus::parse(name, &format!("1; {effect}")).unwrap());
        }
        let id = mixer.play(sound, at(1.0, 0.0, 1.0), false).unwrap();
        mixer.route(id, "Effects");
        let mut out = vec![0.0; (seconds * rate as f32) as usize * 2];
        for block in out.chunks_mut(256) {
            mixer.mix(block);
        }
        out
    }

    fn power(samples: &[f32]) -> f32 {
        samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32
    }

    #[test]
    fn filters_take_away_what_is_on_their_side() {
        for bus in ["Effects", MASTER] {
            let (low, high) = (100.0, 3000.0);
            let clear = power(&tone(high, None, 0.1));
            let muffled = power(&tone(high, Some((bus, "lowpass 300")), 0.1));
            assert!(muffled < clear * 0.02, "{muffled} {clear}");
            let kept = power(&tone(low, Some((bus, "lowpass 1000")), 0.1));
            assert!(kept > power(&tone(low, None, 0.1)) * 0.9);
            let thinned = power(&tone(low, Some((bus, "highpass 1000")), 0.1));
            assert!(thinned < power(&tone(low, None, 0.1)) * 0.02);
        }
    }

    #[test]
    fn echo_and_reverb_ring_on_after_the_sound_ends() {
        let tail = |out: &[f32]| power(&out[out.len() / 2..]);
        assert_eq!(tail(&tone(440.0, None, 0.6)), 0.0);
        let echo = tone(440.0, Some(("Effects", "echo 0.3")), 0.6);
        // The repeat comes 0.3 s later and nothing sounds between.
        assert!(tail(&echo) > 0.001);
        // An echo that has not faded yet keeps the output busy.
        let mut mixer = Mixer::new(8000).unwrap();
        assert!(mixer.is_idle());
        mixer.set_bus(&Bus::parse("a", "1; echo 2").unwrap());
        mixer.mix(&mut [0.0; 16000]);
        assert!(!mixer.is_idle());
        mixer.mix(&mut [0.0; 32000]);
        assert!(mixer.is_idle());
        assert_eq!(power(&echo[2000..4600]), 0.0);
        let room = tone(440.0, Some(("Effects", "reverb 1")), 0.6);
        assert!(tail(&room) > 0.00001, "{}", tail(&room));
        assert!(room.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    }

    /// How loud `frequency` is in the left of `samples`, taken at 8000 a second.
    fn part(samples: &[f32], frequency: f32) -> f32 {
        part_at(8000.0, samples, frequency)
    }

    fn part_at(rate: f32, samples: &[f32], frequency: f32) -> f32 {
        let turn = std::f32::consts::TAU * frequency / rate;
        let (mut a, mut b) = (0.0, 0.0);
        let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
        for (i, s) in left.iter().enumerate() {
            a += s * (turn * i as f32).cos();
            b += s * (turn * i as f32).sin();
        }
        a.hypot(b) * 2.0 / left.len() as f32
    }

    #[test]
    fn the_equalizer_moves_each_part_by_its_decibels() {
        let heard = |frequency, bus| {
            let out = tone_at(48_000, frequency, bus, 0.1);
            part_at(48_000.0, &out[2400..9600], frequency)
        };
        for (effect, low, middle, high) in [
            ("equalizer -12 0 0", -12.0, 0.0, 0.0),
            ("equalizer 0 -9 0", 0.0, -9.0, 0.0),
            ("equalizer 0 0 -6", 0.0, 0.0, -6.0),
        ] {
            for (frequency, wanted) in [(40.0, low), (1000.0, middle), (16_000.0, high)] {
                let bus = Some(("Effects", effect));
                let got = to_db(heard(frequency, bus) / heard(frequency, None));
                assert!((got - wanted).abs() < 1.2, "{effect} {frequency}: {got}");
            }
        }
    }

    #[test]
    fn the_dynamics_hold_what_is_loud_and_leave_what_is_not() {
        // A 0.5 tone to the left of the middle is -9 dB.
        let peak = |out: &[f32]| out[800..1500].iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let before = to_db(peak(&tone(440.0, None, 0.1)));
        let after = |effect| to_db(peak(&tone(440.0, Some(("Effects", effect)), 0.1)));
        let squeezed = after("compressor -29 4 1 1000 0");
        assert!(
            (squeezed - (-29.0 + (before + 29.0) / 4.0)).abs() < 1.0,
            "{squeezed}"
        );
        assert!((after("compressor -29 4 1 1000 6") - squeezed - 6.0).abs() < 0.1);
        assert!((after("compressor -2 4") - before).abs() < 0.1);
        let limited = after("limiter -15");
        assert!((-15.6..=-14.99).contains(&limited), "{limited}");
        assert!((after("limiter -3") - before).abs() < 0.05);
        assert!((after("off limiter -24") - before).abs() < 1e-3);
    }

    #[test]
    fn a_limiter_is_down_before_what_is_loud_comes() {
        // Quiet and then all at once loud: with the gain only then going down it would jump.
        let samples: Vec<f32> = (0..2000)
            .map(|i| (i as f32 * 0.05).sin() * if i < 1005 { 0.2 } else { 1.0 })
            .collect();
        let mut mixer = Mixer::new(8000).unwrap();
        mixer.set_bus(&Bus::parse(MASTER, "1; limiter -12 100").unwrap());
        let sound = Arc::new(Sound::new(8000, 1, samples).unwrap());
        mixer.play(sound, at(1.4, 0.0, 1.0), false).unwrap();
        let mut out = vec![0.0; 3600];
        out.chunks_mut(512).for_each(|block| mixer.mix(block));
        let ceiling = from_db(-12.0);
        assert!(out.iter().all(|s| s.abs() <= ceiling + 1e-6));
        let jumps = out.as_chunks::<2>().0.windows(2);
        let most = jumps.fold(0.0f32, |m, w| m.max((w[0][0] - w[1][0]).abs()));
        assert!(most < 0.05, "{most}");
    }

    #[test]
    fn distortion_adds_overtones_and_a_chorus_thickens() {
        let clean = tone(400.0, None, 0.1);
        let rough = tone(400.0, Some(("Effects", "distortion 0.8")), 0.1);
        assert!(part(&clean, 1200.0) < 0.01 && part(&rough, 1200.0) > 0.05);
        let wide = tone(400.0, Some(("Effects", "chorus 1 5 1")), 0.1);
        let apart = |out: &[f32]| {
            let frames = out.as_chunks::<2>().0.iter();
            frames.fold(0.0f32, |m, [l, r]| m.max((l - r).abs()))
        };
        assert!(apart(&clean) < 1e-4 && apart(&wide) > 0.05);
    }

    #[test]
    fn every_effect_bears_any_number_and_leaves_no_bad_sample() {
        let noise: Vec<f32> = (0..4000u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 8) as f32 / 8_388_608.0 - 1.0)
            .collect();
        let sound = Arc::new(Sound::new(48_000, 1, noise).unwrap());
        for effect in Effect::ALL {
            assert_eq!(Effect::named(effect.name()), Some(effect));
            for rate in [1, 8000, 48_000] {
                let mut mixer = Mixer::new(rate).unwrap();
                let id = mixer.play(sound.clone(), at(4.0, 0.0, 1.0), true).unwrap();
                mixer.route(id, "a");
                for value in [f32::NAN, f32::INFINITY, -1.0, 1e30, -1e30, 1e-30, 0.5, 0.0] {
                    let mut bus = Bus::new("a");
                    bus.effects.push(Unit::new(effect));
                    bus.effects[0].values = [value; MAX_PARAMS];
                    bus.volume = value;
                    mixer.set_bus(&bus);
                    for size in [0, 1, 2, 700] {
                        let mut out = vec![0.0; size];
                        mixer.mix(&mut out);
                        assert!(out.iter().all(|s| s.is_finite()), "{effect:?} {value}");
                    }
                }
            }
        }
        assert_eq!(Effect::named("hum"), None);
        let mut unit = Unit::new(Effect::Echo);
        assert!(unit.set("time", 99.0) && !unit.set("tune", 1.0));
        assert_eq!((unit.get("time"), unit.get("tune")), (Some(2.0), None));
    }

    #[test]
    fn a_held_voice_waits_and_goes_on_from_where_it_was() {
        let sound = std::sync::Arc::new(Sound::new(100, 1, vec![0.5; 20]).unwrap());
        let mut mixer = Mixer::new(100).unwrap();
        let id = mixer.play(sound, at(1.0, 0.0, 1.0), false).unwrap();
        mixer.tag(id, "Music");
        mixer.hold(&["Music".to_string()]);
        let mut out = vec![0.0; 40];
        mixer.mix(&mut out);
        assert!(out.iter().all(|s| *s == 0.0) && mixer.is_playing(id));
        mixer.hold(&[]);
        mixer.mix(&mut out);
        assert!(out.iter().any(|s| *s != 0.0) && !mixer.is_playing(id));
    }
}
