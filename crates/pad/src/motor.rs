// SPDX-License-Identifier: MIT
//! The motors of a pad, which the kernel gives through another file than its buttons.

use std::path::{Path, PathBuf};

use evdev::raw_stream::RawDevice;
use evdev::{FFEffect, FFEffectCode, FFEffectData, FFEffectKind, FFReplay, FFTrigger};
use orbe_input::Vibration;

pub(crate) struct Motor {
    device: RawDevice,
    /// What it is doing; letting go of it stops the motors.
    effect: Option<FFEffect>,
}

impl Motor {
    /// The motors of the pad described in `about`, whose files are in `folder`; `None` when it has
    /// none or this program may not reach them.
    pub(crate) fn find(about: &Path, folder: &Path) -> Option<Motor> {
        let device = RawDevice::open(event_file(about, folder)?).ok()?;
        let shakes = device
            .supported_ff()
            .is_some_and(|ff| ff.contains(FFEffectCode::FF_RUMBLE));
        shakes.then_some(Motor {
            device,
            effect: None,
        })
    }

    /// Vibrates as asked in place of what it was doing. A pad just taken away does nothing.
    pub(crate) fn turn(&mut self, asked: Vibration) {
        self.effect = None;
        if asked.is_still() {
            return;
        }
        if let Ok(mut effect) = self.device.upload_ff_effect(effect(asked)) {
            if effect.play(1).is_ok() {
                self.effect = Some(effect);
            }
        }
    }
}

/// The file of the motors: the `eventN` beside the `jsN`.
fn event_file(about: &Path, folder: &Path) -> Option<PathBuf> {
    std::fs::read_dir(about)
        .ok()?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .find(|name| {
            name.strip_prefix("event")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .map(|name| folder.join(name))
}

fn effect(asked: Vibration) -> FFEffectData {
    let (strong_magnitude, weak_magnitude) = asked.magnitudes();
    FFEffectData {
        direction: 0,
        trigger: FFTrigger::default(),
        replay: FFReplay {
            // Zero would be without end.
            length: asked.millis().max(1),
            delay: 0,
        },
        kind: FFEffectKind::Rumble {
            strong_magnitude,
            weak_magnitude,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_motors_are_beside_the_buttons_and_never_turn_without_end() {
        let dir = std::env::temp_dir().join(format!("orbe-motor-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for name in ["capabilities", "js0", "eventful", "event17"] {
            std::fs::create_dir_all(dir.join(name)).unwrap();
        }
        let files = Path::new("/dev/input");
        assert_eq!(event_file(&dir, files), Some(files.join("event17")));
        // What is there is no device.
        assert!(Motor::find(&dir, &dir).is_none());
        std::fs::remove_dir_all(dir.join("event17")).unwrap();
        assert_eq!(event_file(&dir, files), None);
        let _ = std::fs::remove_dir_all(&dir);

        let short = effect(Vibration::new(None, 1.0, 0.5, 0.0001).unwrap());
        assert_eq!(short.replay.length, 1);
        assert_eq!(
            short.kind,
            FFEffectKind::Rumble {
                strong_magnitude: 65535,
                weak_magnitude: 32768
            }
        );
    }
}
