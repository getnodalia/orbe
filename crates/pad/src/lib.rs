// SPDX-License-Identifier: MIT
//! Gamepads, read through the kernel's joystick devices on Linux (`/dev/input/js0` and on).
//!
//! What a pad reports is said as [`Event`]s with the numbers input maps use: buttons 0 to 3 are
//! the bottom, right, left and top ones of the diamond, then back (4), guide (5), start (6), the
//! sticks (7, 8), the shoulders (9, 10) and the cross (11 to 14). Axes are the left stick (0, 1),
//! the right one (2, 3) and the triggers (4, 5), from 0 to 1.
//!
//! The plain numbers hear every pad; the first four also answer to their own (see
//! [`orbe_input::PAD_BUTTONS`]).
//!
//! On other systems no pad is found.

#[cfg(target_os = "linux")]
mod linux;
mod map;
#[cfg(any(target_os = "linux", test))]
mod share;

pub use map::{translate, Layout};
use orbe_input::Event;

/// The pads of this computer. Ask it what happened once a frame.
#[derive(Default)]
pub struct Pads {
    #[cfg(target_os = "linux")]
    devices: linux::Devices,
}

impl Pads {
    /// Watches the pads plugged in now and later.
    pub fn new() -> Pads {
        Pads::default()
    }

    /// What the pads did since the last call. A pad taken away lets go of everything it held.
    pub fn events(&mut self) -> Vec<Event> {
        #[cfg(target_os = "linux")]
        {
            self.devices.events()
        }
        #[cfg(not(target_os = "linux"))]
        {
            Vec::new()
        }
    }
}
