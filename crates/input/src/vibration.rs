// SPDX-License-Identifier: MIT
//! What a game asks of the motors of a gamepad.

use crate::PAD_PLAYERS;

/// The longest a pad is asked to vibrate at once, in seconds. Browsers refuse more.
pub const MAX_VIBRATION: f32 = 5.0;

/// How hard a pad's two motors turn, and for how long.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vibration {
    /// The pad, from 1 to [`PAD_PLAYERS`]; every pad when `None`.
    pub pad: Option<u8>,
    /// The big motor, whose shake is slow and heavy, from 0 to 1.
    pub strong: f32,
    /// The small one, a fine buzz, from 0 to 1.
    pub weak: f32,
    /// For how long, up to [`MAX_VIBRATION`].
    pub seconds: f32,
}

impl Vibration {
    /// Asks for this, with what is out of range brought into it; `None` for a value that is not a
    /// number or a pad that has no number of its own.
    pub fn new(pad: Option<u8>, strong: f64, weak: f64, seconds: f64) -> Option<Vibration> {
        if pad.is_some_and(|p| !(1..=PAD_PLAYERS).contains(&p))
            || [strong, weak, seconds].iter().any(|v| v.is_nan())
        {
            return None;
        }
        Some(Vibration {
            pad,
            strong: strong.clamp(0.0, 1.0) as f32,
            weak: weak.clamp(0.0, 1.0) as f32,
            seconds: seconds.clamp(0.0, f64::from(MAX_VIBRATION)) as f32,
        })
    }

    /// Whether it asks for the pad to be still.
    pub fn is_still(&self) -> bool {
        self.seconds <= 0.0 || (self.strong <= 0.0 && self.weak <= 0.0)
    }

    /// How long, in thousandths of a second.
    pub fn millis(&self) -> u16 {
        (self.seconds * 1000.0).round() as u16
    }

    /// Both motors from 0 to 65535, the strong one first.
    pub fn magnitudes(&self) -> (u16, u16) {
        let whole = |v: f32| (v * f32::from(u16::MAX)).round() as u16;
        (whole(self.strong), whole(self.weak))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_numbers_are_brought_into_range_or_refused() {
        let v = Vibration::new(Some(2), 3.0, -1.0, f64::INFINITY).unwrap();
        assert_eq!((v.strong, v.weak, v.seconds), (1.0, 0.0, MAX_VIBRATION));
        assert_eq!((v.magnitudes(), v.millis()), ((65535, 0), 5000));
        assert!(!v.is_still());
        assert_eq!(Vibration::new(None, f64::NAN, 0.0, 1.0), None);
        assert_eq!(Vibration::new(Some(0), 1.0, 1.0, 1.0), None);
        assert_eq!(Vibration::new(Some(5), 1.0, 1.0, 1.0), None);
        assert!(Vibration::new(None, 0.0, 0.0, 1.0).unwrap().is_still());
        assert!(Vibration::new(None, 1.0, 1.0, -1.0).unwrap().is_still());
    }
}
