// SPDX-License-Identifier: MIT
//! The size a game is made for, and what it does in windows of another size.

/// The narrowest and the widest a game can be made for, either way.
pub const SCREEN_SIDES: std::ops::RangeInclusive<u32> = 16..=4096;

/// How many times wider or taller than it was made for a game that expands gets; past that,
/// the rest of the window stays empty.
const MOST_WIDE: f32 = 4.0;

/// What a game does in a window of another size than its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Grows {
    /// It gets bigger or smaller with the window, and shows more where there is room.
    #[default]
    Expand,
    /// It gets bigger or smaller with the window and shows the same, between bars.
    Fit,
    /// It keeps its size: a bigger window shows more.
    Free,
}

impl Grows {
    /// Every one, in the order they are offered.
    pub const ALL: [Grows; 3] = [Grows::Expand, Grows::Fit, Grows::Free];

    /// Its name in a project file.
    pub fn name(self) -> &'static str {
        match self {
            Grows::Expand => "expand",
            Grows::Fit => "fit",
            Grows::Free => "free",
        }
    }
}

/// The screen a game is made for (`[screen]` in a project file).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    /// How wide it is, in the game's units.
    pub width: u32,
    /// How tall it is.
    pub height: u32,
    /// What happens in a window of another size.
    pub grows: Grows,
    /// Whether the game fills the screen from the start.
    pub full: bool,
}

impl Default for Screen {
    fn default() -> Screen {
        Screen {
            width: 1152,
            height: 648,
            grows: Grows::Expand,
            full: false,
        }
    }
}

/// How a game is shown in a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fitted {
    /// The size of the game's screen, in its own units.
    pub size: (u32, u32),
    /// Where its picture starts in the window.
    pub corner: (f32, f32),
    /// The size of its picture in the window.
    pub shown: (f32, f32),
}

impl Screen {
    /// The screen of a game whose project says nothing about it.
    pub(crate) fn unsaid() -> Screen {
        Screen {
            grows: Grows::Free,
            ..Screen::default()
        }
    }

    /// Its size, in the game's units.
    pub fn size(&self) -> (f32, f32) {
        (self.width as f32, self.height as f32)
    }

    /// Says what is wrong with it, if anything.
    pub fn check(&self) -> Result<(), &'static str> {
        if SCREEN_SIDES.contains(&self.width) && SCREEN_SIDES.contains(&self.height) {
            Ok(())
        } else {
            Err("a screen is from 16 to 4096 across and down")
        }
    }

    /// How the game is shown in a window of `width` by `height`.
    pub fn fitted(&self, width: f32, height: f32) -> Fitted {
        let side = |v: f32| if v.is_finite() { v.max(1.0) } else { 1.0 };
        let (width, height) = (side(width), side(height));
        let (w, h) = (self.width.max(1) as f32, self.height.max(1) as f32);
        let by = (width / w).min(height / h);
        let room = |window: f32, own: f32| (window / by).round().clamp(own, own * MOST_WIDE);
        let size = match self.grows {
            Grows::Free => {
                return Fitted {
                    size: (width as u32, height as u32),
                    corner: (0.0, 0.0),
                    shown: (width, height),
                }
            }
            Grows::Fit => (w, h),
            Grows::Expand => (room(width, w), room(height, h)),
        };
        // Less than half a unit is lost to rounding: the picture covers it.
        let cover = |window: f32, units: f32| {
            let shown = units * by;
            if (shown - window).abs() <= by {
                window
            } else {
                shown.min(window)
            }
        };
        let shown = (cover(width, size.0), cover(height, size.1));
        Fitted {
            size: (size.0 as u32, size.1 as u32),
            corner: ((width - shown.0) / 2.0, (height - shown.1) / 2.0),
            shown,
        }
    }

    /// Reads one setting of a project's `[screen]`.
    pub(crate) fn read(&mut self, key: &str, value: &str) -> Result<(), String> {
        let mut to = *self;
        match key {
            "width" | "height" => {
                let side = value
                    .parse()
                    .map_err(|_| format!("the {key} of the screen must be a whole number"))?;
                if key == "width" {
                    to.width = side;
                } else {
                    to.height = side;
                }
            }
            "grows" => {
                to.grows = Grows::ALL
                    .into_iter()
                    .find(|g| g.name() == value)
                    .ok_or_else(|| "grows must be expand, fit or free".to_string())?;
            }
            "fullscreen" => {
                to.full = match value {
                    "true" => true,
                    "false" => false,
                    _ => return Err("fullscreen must be true or false".to_string()),
                };
            }
            _ => return Err(format!("unknown setting `{key}`")),
        }
        to.check()?;
        *self = to;
        Ok(())
    }

    pub(crate) fn to_text(self) -> String {
        let full = if self.full { "fullscreen = true\n" } else { "" };
        format!(
            "\n[screen]\nwidth = {}\nheight = {}\ngrows = {}\n{full}",
            self.width,
            self.height,
            self.grows.name()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Project;

    fn screen(grows: Grows) -> Screen {
        Screen {
            width: 800,
            height: 400,
            grows,
            full: false,
        }
    }

    #[test]
    fn a_game_follows_its_window_the_way_it_was_told() {
        let shown = |grows, w, h| screen(grows).fitted(w, h);
        // As big as the window lets it be, with bars.
        let fit = shown(Grows::Fit, 1600.0, 1000.0);
        assert_eq!(fit.size, (800, 400));
        assert_eq!((fit.corner, fit.shown), ((0.0, 100.0), (1600.0, 800.0)));
        // The same, but the room of the bars is the game's too.
        let expand = shown(Grows::Expand, 1600.0, 1000.0);
        assert_eq!(expand.size, (800, 500));
        assert_eq!(
            (expand.corner, expand.shown),
            ((0.0, 0.0), (1600.0, 1000.0))
        );
        let free = shown(Grows::Free, 1600.0, 1000.0);
        assert_eq!((free.size, free.shown), ((1600, 1000), (1600.0, 1000.0)));
        // A window that is all width does not make a game without an end.
        let strip = shown(Grows::Expand, 9000.0, 100.0);
        assert_eq!(strip.size, (3200, 400));
        assert_eq!(strip.shown, (800.0, 100.0));
        for grows in Grows::ALL {
            for bad in [f32::NAN, 0.0, -5.0, f32::INFINITY] {
                let fitted = shown(grows, bad, bad);
                assert!(fitted.size.0 >= 1 && fitted.shown.0 >= 1.0, "{fitted:?}");
            }
        }
    }

    #[test]
    fn the_screen_is_kept_in_the_project() {
        for full in [false, true] {
            let project = Project {
                screen: Screen {
                    full,
                    ..screen(Grows::Fit)
                },
                ..Project::default()
            };
            assert_eq!(Project::from_text(&project.to_text()), Ok(project));
        }
        // A project from before there were screens stays as it was.
        let older = Project::from_text("orbe_project 1\n").unwrap();
        assert_eq!(older.screen.grows, Grows::Free);
        for bad in [
            "width = 5",
            "height = 9000",
            "width = a",
            "grows = up",
            "fullscreen = 1",
            "a = 1",
        ] {
            let text = format!("orbe_project 1\n[screen]\n{bad}\n");
            assert_eq!(Project::from_text(&text).unwrap_err().line, 3, "{bad}");
        }
    }
}
