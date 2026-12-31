// SPDX-License-Identifier: MIT
//! Sound while a game plays, in the editor or in an exported game.
//!
//! A [`Speaker`] owns a thread that reads and decodes the WAV files a game asks for, mixes them
//! with `orbe-audio` and plays the result. On Linux it writes raw 32-bit float stereo to the
//! standard input of a small system player (`paplay`, which PipeWire's pulse layer also
//! provides, or `aplay`); on Windows and macOS it feeds the default output device. The game
//! never waits for the disk, the decoder or the sound card, and an output that blocks only
//! blocks that thread. In a web page there are no threads: [`Speaker::pump`] mixes a little ahead
//! on every frame and hands it to the page's audio context. A sound is a file on disk or bytes the caller already holds (an exported
//! game keeps its sounds in its pack).
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

#[cfg(any(windows, target_os = "macos"))]
mod device;
mod feed;
#[cfg(target_arch = "wasm32")]
mod page;

pub use orbe_audio::{
    from_db, meter, to_db, Bus, Effect, Heard, Param, Unit, MASTER, MAX_EFFECTS, MAX_VOLUME,
};
use orbe_audio::{Mixer, Sound, VoiceId};
use std::collections::HashMap;
#[cfg(not(target_arch = "wasm32"))]
use std::io::Write;
use std::path::PathBuf;
#[cfg(not(target_arch = "wasm32"))]
use std::process::{Child, Command as Process, Stdio};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::TryRecvError;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

/// The rate the mixer and the player work at.
#[cfg(not(target_arch = "wasm32"))]
const RATE: u32 = 48_000;
/// Frames mixed and written at a time (about 21 ms).
const BLOCK: usize = 1024;
/// Largest sound file read, in bytes.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Most different sounds kept decoded.
const MAX_CACHED: usize = 64;

/// Where a sound's WAV data comes from.
#[derive(Clone, Debug)]
enum Source {
    /// A file, read when the sound is first needed.
    File(PathBuf),
    /// Bytes the caller holds, known by `name`.
    Bytes(String, Arc<[u8]>),
}

impl Source {
    /// What identifies the sound in the cache and in problems.
    fn name(&self) -> String {
        match self {
            Source::File(path) => path.display().to_string(),
            Source::Bytes(name, _) => name.clone(),
        }
    }
}

/// How a sound is to be played.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct How {
    /// What [`Speaker::change`], [`Speaker::stop`] and [`Speaker::ended`] know the sound by.
    pub voice: u64,
    /// How it is heard as it starts.
    pub heard: Heard,
    /// Seconds it takes to be heard in full.
    pub fade_in: f32,
    /// Whether it repeats.
    pub looping: bool,
    /// The bus it plays on; empty for the master one.
    pub bus: String,
    /// What [`Speaker::hold`] knows the sound by; empty for one nothing holds.
    pub tag: String,
}

/// How loud the left and the right of each bus are.
pub type Levels = Vec<(String, [f32; 2])>;

/// What a desk tells the speaker.
#[derive(Clone)]
struct Back {
    ended: Sender<u64>,
    levels: Arc<Mutex<Levels>>,
}

impl Back {
    /// A way back with what the speaker reads from it.
    fn new() -> (Back, Receiver<u64>, Arc<Mutex<Levels>>) {
        let (over, ended) = channel();
        let levels = Arc::default();
        let back = Back {
            ended: over,
            levels: Arc::clone(&levels),
        };
        (back, ended, levels)
    }
}

enum Command {
    Play { source: Source, how: How },
    Bus(Bus),
    Listen(Vec<String>, Vec<String>),
    Hold(Vec<String>),
    Change(u64, Heard),
    Stop(u64, f32),
}

/// The sound output of a running game.
pub struct Speaker {
    commands: Sender<Command>,
    problems: Receiver<String>,
    ended: Receiver<u64>,
    levels: Arc<Mutex<Levels>>,
    /// What was last asked to be held, so that asking again says nothing.
    held: Mutex<Vec<String>>,
    #[cfg(target_arch = "wasm32")]
    page: std::cell::RefCell<page::Page>,
}

fn load(source: &Source) -> Result<Sound, String> {
    match source {
        Source::File(file) => {
            let len = std::fs::metadata(file).map_err(|e| e.to_string())?.len();
            if len > MAX_FILE_BYTES {
                return Err("the file is too large".into());
            }
            let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
            Sound::decode(&bytes).map_err(|e| e.to_string())
        }
        Source::Bytes(_, bytes) => {
            if bytes.len() as u64 > MAX_FILE_BYTES {
                return Err("the file is too large".into());
            }
            Sound::decode(bytes).map_err(|e| e.to_string())
        }
    }
}

/// The programs that can play raw float stereo from their standard input, with their arguments.
#[cfg(not(any(windows, target_os = "macos", target_arch = "wasm32")))]
fn players() -> Vec<(&'static str, Vec<&'static str>)> {
    vec![
        (
            "paplay",
            vec![
                "--raw",
                "--rate=48000",
                "--channels=2",
                "--format=float32le",
            ],
        ),
        (
            "aplay",
            vec![
                "-q", "-t", "raw", "-f", "FLOAT_LE", "-r", "48000", "-c", "2",
            ],
        ),
    ]
}

/// Where the mixed blocks of stereo frames go.
#[cfg(not(target_arch = "wasm32"))]
trait Sink {
    /// Writes a block, waiting while the output is full; `false` once it takes no more.
    fn write(&mut self, block: &[f32]) -> bool;
}

/// A player program's standard input, stopped with the sink.
#[cfg(not(target_arch = "wasm32"))]
struct Pipe {
    child: Child,
    bytes: Vec<u8>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Sink for Pipe {
    fn write(&mut self, block: &[f32]) -> bool {
        self.bytes.clear();
        for sample in block {
            self.bytes.extend_from_slice(&sample.to_le_bytes());
        }
        match self.child.stdin.as_mut() {
            Some(out) => out.write_all(&self.bytes).is_ok(),
            None => false,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Pipe {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The mixer and the sounds it has already read.
struct Desk {
    mixer: Mixer,
    cache: HashMap<String, Arc<Sound>>,
    /// The sounds that play, as the game and as the mixer know them.
    playing: Vec<(u64, VoiceId)>,
    back: Back,
}

impl Desk {
    fn new(rate: u32, back: Back) -> Option<Desk> {
        Some(Desk {
            mixer: Mixer::new(rate)?,
            cache: HashMap::new(),
            playing: Vec::new(),
            back,
        })
    }

    /// The next stretch of sound, saying which sounds came to their end in it.
    fn mix(&mut self, block: &mut [f32]) {
        self.mixer.mix(block);
        self.settle();
        let quiet = self.mixer.is_idle();
        let mut levels = self.back.levels.lock().unwrap_or_else(|e| e.into_inner());
        levels.clear();
        // Nothing more is mixed until something plays, so what is told last has to be silence.
        levels.extend(self.mixer.levels().map(|(name, level)| {
            let level = if quiet { [0.0; 2] } else { level };
            (name.to_string(), level)
        }));
    }

    /// Lets go of the sounds that no longer play and says so.
    fn settle(&mut self) {
        let (mixer, ended) = (&self.mixer, &self.back.ended);
        self.playing.retain(|(voice, id)| {
            let on = mixer.is_playing(*id);
            if !on {
                let _ = ended.send(*voice);
            }
            on
        });
    }

    /// How the mixer knows a sound that plays.
    fn known(&self, voice: u64) -> Option<VoiceId> {
        let found = self.playing.iter().find(|(v, _)| *v == voice)?;
        Some(found.1)
    }

    /// Does what the game asked for; a sound that cannot be read is the error, as `name: why`.
    fn obey(&mut self, command: Command) -> Result<(), String> {
        let (source, how) = match command {
            Command::Play { source, how } => (source, how),
            Command::Change(voice, heard) => {
                if let Some(id) = self.known(voice) {
                    self.mixer.change(id, heard);
                }
                return Ok(());
            }
            Command::Stop(voice, fade) => {
                if let Some(id) = self.known(voice) {
                    self.mixer.fade_out(id, fade);
                    self.settle();
                }
                return Ok(());
            }
            Command::Bus(bus) => {
                self.mixer.set_bus(&bus);
                return Ok(());
            }
            Command::Listen(only, muted) => {
                self.mixer.listen(&only, &muted);
                return Ok(());
            }
            Command::Hold(tags) => {
                self.mixer.hold(&tags);
                return Ok(());
            }
        };
        let voice = how.voice;
        let played = self.play(&source, &how);
        if !matches!(played, Ok(true)) {
            let _ = self.back.ended.send(voice);
        }
        played.map(|_| ())
    }

    /// Starts a sound. Whether it plays: too many at once and it does not.
    fn play(&mut self, source: &Source, how: &How) -> Result<bool, String> {
        let name = source.name();
        let sound = match self.cache.get(&name) {
            Some(sound) => Arc::clone(sound),
            None => {
                let sound = Arc::new(load(source).map_err(|e| format!("{name}: {e}"))?);
                if self.cache.len() < MAX_CACHED {
                    self.cache.insert(name, Arc::clone(&sound));
                }
                sound
            }
        };
        let mixer = &mut self.mixer;
        let Some(id) = mixer.play(sound, how.heard, how.looping) else {
            return Ok(false);
        };
        mixer.route(id, &how.bus);
        mixer.tag(id, &how.tag);
        if how.fade_in > 0.0 {
            mixer.fade_in(id, how.fade_in);
        }
        self.playing.push((how.voice, id));
        Ok(true)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn run(commands: Receiver<Command>, problems: Sender<String>, mut desk: Desk, out: &mut dyn Sink) {
    let mut block = vec![0.0f32; BLOCK * 2];
    let obey = |desk: &mut Desk, command: Command| {
        if let Err(problem) = desk.obey(command) {
            let _ = problems.send(problem);
        }
    };
    'run: loop {
        if desk.mixer.is_idle() {
            // Nothing to hear: wait for the next request instead of writing silence.
            match commands.recv() {
                Ok(command) => obey(&mut desk, command),
                Err(_) => break,
            }
        }
        loop {
            match commands.try_recv() {
                Ok(command) => obey(&mut desk, command),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break 'run,
            }
        }
        desk.mix(&mut block);
        if !out.write(&block) {
            break;
        }
    }
}

impl Speaker {
    /// Opens the system's sound output, or says why it cannot.
    pub fn open() -> Result<Speaker, String> {
        Speaker::system()
    }

    #[cfg(any(windows, target_os = "macos"))]
    fn system() -> Result<Speaker, String> {
        device::open()
    }

    #[cfg(not(any(windows, target_os = "macos", target_arch = "wasm32")))]
    fn system() -> Result<Speaker, String> {
        if !cfg!(target_os = "linux") {
            return Err("sound is not played on this system yet".into());
        }
        for (program, args) in players() {
            if let Ok(speaker) = Speaker::through(program, &args) {
                return Ok(speaker);
            }
        }
        Err("no sound player found (install paplay or aplay)".into())
    }

    #[cfg(target_arch = "wasm32")]
    fn system() -> Result<Speaker, String> {
        page::open()
    }

    /// Keeps the sound going in a web page; to be called once a frame. Elsewhere a thread does it
    /// and this does nothing.
    pub fn pump(&self) {
        #[cfg(target_arch = "wasm32")]
        self.page.borrow_mut().pump();
    }

    /// Writes the mix to the standard input of `program` run with `args`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn through(program: &str, args: &[&str]) -> Result<Speaker, String> {
        let child = Process::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("{program}: {e}"))?;
        let (commands, command_rx) = channel();
        let (problem_tx, problems) = channel();
        let (back, ended, levels) = Back::new();
        std::thread::Builder::new()
            .name("orbe-sound".into())
            .spawn(move || {
                let mut pipe = Pipe {
                    child,
                    bytes: Vec::with_capacity(BLOCK * 8),
                };
                if let Some(desk) = Desk::new(RATE, back) {
                    run(command_rx, problem_tx, desk, &mut pipe);
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Speaker {
            commands,
            problems,
            ended,
            held: Mutex::default(),
            levels,
        })
    }

    /// Asks for the WAV file `file` to be played; whether it could be read is reported later by
    /// [`Speaker::problem`].
    pub fn play(&self, file: PathBuf, how: How) -> bool {
        self.send(Source::File(file), how)
    }

    /// Asks for the WAV data `bytes`, known as `name` in the cache and in problems, to be played.
    pub fn play_bytes(&self, name: &str, bytes: Arc<[u8]>, how: How) -> bool {
        self.send(Source::Bytes(name.to_string(), bytes), how)
    }

    /// Sets a bus for the sounds on it, those playing too.
    pub fn set_bus(&self, bus: Bus) -> bool {
        self.commands.send(Command::Bus(bus)).is_ok()
    }

    /// Lets only some buses be heard, all of them when `only` is empty, and none of `muted`.
    pub fn listen(&self, only: Vec<String>, muted: Vec<String>) -> bool {
        self.commands.send(Command::Listen(only, muted)).is_ok()
    }

    /// How loud the left and the right of each bus are, `1` being full.
    pub fn levels(&self) -> Levels {
        self.levels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn send(&self, source: Source, how: How) -> bool {
        self.commands.send(Command::Play { source, how }).is_ok()
    }

    /// Holds the sounds with these tags where they are and lets the others go on.
    pub fn hold(&self, tags: &[String]) {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        if *held != tags {
            *held = tags.to_vec();
            let _ = self.commands.send(Command::Hold(held.clone()));
        }
    }

    /// Says how a sound that plays is heard from now on.
    pub fn change(&self, voice: u64, heard: Heard) -> bool {
        self.commands.send(Command::Change(voice, heard)).is_ok()
    }

    /// Stops a sound, letting it go quiet over `fade` seconds.
    pub fn stop(&self, voice: u64, fade: f32) -> bool {
        self.commands.send(Command::Stop(voice, fade)).is_ok()
    }

    /// The next sound that is over: it came to its end, was stopped or could not be played.
    pub fn ended(&self) -> Option<u64> {
        self.ended.try_recv().ok()
    }

    /// The next file that could not be played, as `path: reason`.
    pub fn problem(&self) -> Option<String> {
        self.problems.try_recv().ok()
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wav(frames: usize) -> Vec<u8> {
        let samples: Vec<i16> = (0..frames)
            .map(|i| ((i as f32 * 0.1).sin() * 12_000.0) as i16)
            .collect();
        let data_len = (samples.len() * 2) as u32;
        let mut v = Vec::new();
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&(36 + data_len).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&RATE.to_le_bytes());
        v.extend_from_slice(&(RATE * 2).to_le_bytes());
        v.extend_from_slice(&2u16.to_le_bytes());
        v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&data_len.to_le_bytes());
        for s in samples {
            v.extend_from_slice(&s.to_le_bytes());
        }
        v
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orbe-speaker-sound-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn a_requested_wav_reaches_the_player_as_float_stereo_and_a_bad_one_is_reported() {
        let sound = temp("tone.wav");
        std::fs::write(&sound, wav(4800)).unwrap();
        let out = temp("out.raw");
        let _ = std::fs::remove_file(&out);
        let speaker = Speaker::through("sh", &["-c", &format!("cat > '{}'", out.display())])
            .expect("sh starts");
        assert!(speaker.play(sound, How::default()));
        assert!(speaker.play(temp("missing.wav"), How::default()));
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut problem = None;
        while problem.is_none() && Instant::now() < deadline {
            problem = speaker.problem();
            std::thread::sleep(Duration::from_millis(20));
        }
        let problem = problem.expect("the missing file is reported");
        assert!(problem.contains("missing.wav"), "{problem}");
        // A block written is a whole number of stereo float frames and holds sound.
        while std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0) < (BLOCK * 8) as u64 {
            assert!(Instant::now() < deadline, "the player got no audio");
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(speaker);
        let bytes = std::fs::read(&out).unwrap();
        assert_eq!(bytes.len() % 8, 0);
        let peak = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]).abs())
            .fold(0.0f32, f32::max);
        assert!(peak > 0.1 && peak <= 1.0, "{peak}");
    }

    #[test]
    fn sound_held_in_memory_is_played_and_bad_data_is_reported_by_name() {
        let out = temp("bytes.raw");
        let _ = std::fs::remove_file(&out);
        let speaker = Speaker::through("sh", &["-c", &format!("cat > '{}'", out.display())])
            .expect("sh starts");
        let good: Arc<[u8]> = wav(4800).into();
        assert!(speaker.play_bytes("res://tone.wav", good, How::default()));
        assert!(speaker.play_bytes(
            "res://bad.wav",
            Arc::from(&b"not a wav"[..]),
            How::default()
        ));
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut problem = None;
        while problem.is_none() && Instant::now() < deadline {
            problem = speaker.problem();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(problem
            .expect("bad data is reported")
            .starts_with("res://bad.wav"));
        while std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0) < (BLOCK * 8) as u64 {
            assert!(Instant::now() < deadline, "the player got no audio");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The next sound that ends, waiting for it.
    fn next_ended(speaker: &Speaker) -> Option<u64> {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(voice) = speaker.ended() {
                return Some(voice);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    #[test]
    fn it_is_said_which_sounds_are_over() {
        // Nothing holds this output back, so a sound lasts as long as its mixing.
        let speaker = Speaker::through("sh", &["-c", "cat > /dev/null"]).expect("sh starts");
        let how = |voice, looping| How {
            voice,
            looping,
            ..How::default()
        };
        let tone: Arc<[u8]> = wav(4800).into();
        speaker.play_bytes("tone", Arc::clone(&tone), how(7, false));
        assert_eq!(next_ended(&speaker), Some(7));
        speaker.play_bytes("bad", Arc::from(&b"no"[..]), how(8, false));
        assert_eq!(next_ended(&speaker), Some(8));
        // One that repeats never ends by itself.
        speaker.set_bus(Bus::parse("Music", "0.5").unwrap());
        let on_music = How {
            bus: "Music".into(),
            ..how(9, true)
        };
        speaker.play_bytes("tone", tone, on_music);
        std::thread::sleep(Duration::from_millis(100));
        let levels = speaker.levels();
        let music = levels.iter().find(|(name, _)| name == "Music").unwrap();
        assert!((0.1..0.2).contains(&music.1[0]), "{levels:?}");
        assert_eq!(speaker.ended(), None);
        speaker.change(
            9,
            Heard {
                volume: 0.5,
                ..Heard::default()
            },
        );
        speaker.stop(9, 0.1);
        assert_eq!(next_ended(&speaker), Some(9));
        // How loud it is now is told, and that is not at all.
        assert!(speaker.levels().iter().all(|(_, level)| *level == [0.0; 2]));
        // Nothing by that name plays any more.
        speaker.stop(9, 0.0);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(speaker.ended(), None);
    }

    #[test]
    fn a_missing_player_program_is_an_error_not_a_crash() {
        assert!(Speaker::through("orbe-no-such-player", &[]).is_err());
    }
}
