// SPDX-License-Identifier: MIT
//! The kernel's joystick devices, read without waiting.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use orbe_input::{Event, Input, Vibration};

use crate::map::{translate, Layout};
use crate::motor::Motor;
use crate::share::Shared;

/// `O_NONBLOCK`, the same on every processor Orbe is built for.
const NONBLOCK: i32 = 0o4000;
/// The size of one report.
const REPORT: usize = 8;
/// The devices looked for.
const PADS: u8 = 8;
/// The most reports read from one pad in one call, so a broken one cannot hold up the game.
const MOST: usize = 256;
/// How often new pads are looked for.
const LOOK: Duration = Duration::from_secs(2);

struct Device {
    file: File,
    layout: Layout,
    /// What it holds down and the axes it has moved, to let go of when it is taken away.
    held: BTreeSet<Input>,
    moved: BTreeSet<u8>,
    /// What turns its motors, looked for the first time it is asked to vibrate.
    motor: Option<Option<Motor>>,
}

impl Device {
    /// Reads what is waiting into `events`; `false` when the device is gone.
    fn read(&mut self, events: &mut Vec<Event>) -> bool {
        let mut report = [0u8; REPORT];
        for _ in 0..MOST {
            match self.file.read(&mut report) {
                Ok(REPORT) => {
                    let [_, _, _, _, low, high, kind, number] = report;
                    let value = i16::from_le_bytes([low, high]);
                    for event in translate(self.layout, kind, number, value) {
                        match event {
                            Event::Button { input, down: true } => {
                                self.held.insert(input);
                            }
                            Event::Button { input, down: false } => {
                                self.held.remove(&input);
                            }
                            Event::Axis { axis, .. } => {
                                self.moved.insert(axis);
                            }
                            Event::MousePosition(_) | Event::MouseMoved(_) => {}
                        }
                        events.push(event);
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => return true,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                _ => return false,
            }
        }
        true
    }

    fn let_go(&self, events: &mut Vec<Event>) {
        events.extend(
            self.held
                .iter()
                .map(|&input| Event::Button { input, down: false }),
        );
        events.extend(
            self.moved
                .iter()
                .map(|&axis| Event::Axis { axis, value: 0.0 }),
        );
    }
}

pub(crate) struct Devices {
    /// Where the devices are, and where the system describes them.
    folder: PathBuf,
    about: PathBuf,
    open: BTreeMap<u8, Device>,
    shared: Shared,
    looked: Option<Instant>,
}

impl Default for Devices {
    fn default() -> Self {
        Devices::in_folders("/dev/input".into(), "/sys/class/input".into())
    }
}

impl Devices {
    fn in_folders(folder: PathBuf, about: PathBuf) -> Devices {
        Devices {
            folder,
            about,
            open: BTreeMap::new(),
            shared: Shared::default(),
            looked: None,
        }
    }

    fn look(&mut self) {
        for n in 0..PADS {
            if self.open.contains_key(&n) {
                continue;
            }
            let path = self.folder.join(format!("js{n}"));
            let Ok(file) = OpenOptions::new()
                .read(true)
                .custom_flags(NONBLOCK)
                .open(path)
            else {
                continue;
            };
            let maker = self.about.join(format!("js{n}/device/id/vendor"));
            let vendor = std::fs::read_to_string(maker)
                .ok()
                .and_then(|s| u16::from_str_radix(s.trim(), 16).ok())
                .unwrap_or(0);
            self.open.insert(
                n,
                Device {
                    file,
                    layout: Layout::of_maker(vendor),
                    held: BTreeSet::new(),
                    moved: BTreeSet::new(),
                    motor: None,
                },
            );
        }
    }

    pub(crate) fn vibrate(&mut self, asked: Vibration) {
        for (n, device) in &mut self.open {
            if asked.pad.is_some_and(|pad| pad != n + 1) {
                continue;
            }
            let motor = device.motor.get_or_insert_with(|| {
                let about = self.about.join(format!("js{n}/device"));
                Motor::find(&about, &self.folder)
            });
            if let Some(motor) = motor {
                motor.turn(asked);
            }
        }
    }

    pub(crate) fn events(&mut self) -> Vec<Event> {
        if self.looked.is_none_or(|t| t.elapsed() >= LOOK) {
            self.looked = Some(Instant::now());
            self.look();
        }
        let mut events = Vec::new();
        let shared = &mut self.shared;
        self.open.retain(|&n, device| {
            let mut raw = Vec::new();
            let there = device.read(&mut raw);
            if !there {
                device.let_go(&mut raw);
            }
            // The pad of `js0` is the first one.
            for event in raw {
                shared.say(n + 1, event, &mut events);
            }
            there
        });
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_become_events_and_a_pad_taken_away_lets_go() {
        let dir = std::env::temp_dir().join(format!("orbe-pad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("about/js0/device/id")).unwrap();
        std::fs::write(dir.join("about/js0/device/id/vendor"), "054c\n").unwrap();
        // Triangle held, and the left stick pushed right. A plain file ends, as a pad that is
        // pulled out does.
        let reports = [0, 0, 0, 0, 1, 0, 1, 2, 0, 0, 0, 0, 0xff, 0x7f, 2, 0];
        std::fs::write(dir.join("js0"), reports).unwrap();
        let mut devices = Devices::in_folders(dir.clone(), dir.join("about"));
        let button = |b, down| Event::Button {
            input: Input::PadButton(b),
            down,
        };
        let axis = |axis, value| Event::Axis { axis, value };
        assert_eq!(
            devices.events(),
            [
                button(35, true),
                button(3, true),
                axis(16, 1.0),
                axis(0, 1.0),
                button(35, false),
                button(3, false),
                axis(16, 0.0),
                axis(0, 0.0),
            ]
        );
        assert!(devices.open.is_empty());
        // With no pad there is nothing to shake.
        devices.vibrate(Vibration::new(None, 1.0, 1.0, 1.0).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
