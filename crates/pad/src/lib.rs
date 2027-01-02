// SPDX-License-Identifier: MIT
//! Gamepads, read through the kernel's joystick devices on Linux (`/dev/input/js0` and on) and
//! through the system's own gamepad support on Windows and macOS.
//!
//! What a pad reports is said as [`Event`]s with the numbers input maps use: buttons 0 to 3 are
//! the bottom, right, left and top ones of the diamond, then back (4), guide (5), start (6), the
//! sticks (7, 8), the shoulders (9, 10) and the cross (11 to 14). Axes are the left stick (0, 1),
//! the right one (2, 3) and the triggers (4, 5), from 0 to 1.
//!
//! The plain numbers hear every pad; the first four also answer to their own (see
//! [`orbe_input::PAD_BUTTONS`]).
//!
//! [`Pads::vibrate`] turns their motors, where the system lets a program do it: not on macOS.
//!
//! A web page reads them from the browser. On any other system no pad is found.

#[cfg(target_os = "linux")]
mod linux;
mod map;
#[cfg(target_os = "linux")]
mod motor;
#[cfg(any(windows, target_os = "macos", target_arch = "wasm32", test))]
// Elsewhere it is only compiled for its tests, which do not name every part.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
mod other;
#[cfg(target_arch = "wasm32")]
mod page;
#[cfg(any(
    target_os = "linux",
    windows,
    target_os = "macos",
    target_arch = "wasm32",
    test
))]
mod share;
#[cfg(any(windows, target_os = "macos"))]
mod system;

pub use map::{translate, Layout};
use orbe_input::{Event, Vibration};

/// The pads of this computer. Ask it what happened once a frame.
#[derive(Default)]
pub struct Pads {
    #[cfg(target_os = "linux")]
    devices: linux::Devices,
    #[cfg(any(windows, target_os = "macos"))]
    devices: system::Devices,
    #[cfg(target_arch = "wasm32")]
    devices: page::Devices,
}

impl Pads {
    /// Watches the pads plugged in now and later.
    pub fn new() -> Pads {
        Pads::default()
    }

    /// Has a pad, or every one, vibrate as asked in place of what it was doing. A pad with no
    /// motors, or a system that does not reach them, stays still.
    pub fn vibrate(&mut self, asked: Vibration) {
        #[cfg(any(
            target_os = "linux",
            windows,
            target_os = "macos",
            target_arch = "wasm32"
        ))]
        self.devices.vibrate(asked);
        #[cfg(not(any(
            target_os = "linux",
            windows,
            target_os = "macos",
            target_arch = "wasm32"
        )))]
        let _ = asked;
    }

    /// What the pads did since the last call. A pad taken away lets go of everything it held.
    pub fn events(&mut self) -> Vec<Event> {
        #[cfg(any(
            target_os = "linux",
            windows,
            target_os = "macos",
            target_arch = "wasm32"
        ))]
        {
            self.devices.events()
        }
        #[cfg(not(any(
            target_os = "linux",
            windows,
            target_os = "macos",
            target_arch = "wasm32"
        )))]
        {
            Vec::new()
        }
    }
}
