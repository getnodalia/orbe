// SPDX-License-Identifier: MIT
//! The editor's settings, kept in a small text file in the person's configuration folder.
//! A missing, unreadable or odd file means the defaults; it never stops the editor.

use egui::ThemePreference;
use nodalia_splash::preference::STAYS;
use std::path::{Path, PathBuf};

/// Largest settings file read, in bytes.
const MAX_BYTES: u64 = 16 * 1024;

/// Percentages relative to the operating system's display scale.
pub const SCALES: [u16; 5] = [90, 100, 110, 125, 150];

/// What the person chose in Preferences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Light, dark or follow the system.
    pub theme: ThemePreference,
    pub scale: u16,
    /// Whether Orbe draws its own window controls (Linux only).
    pub ndl_controls: bool,
    /// Whether the loading banner shows while the editor gets ready.
    pub loading_banner: bool,
    /// How many seconds the banner stays at least, one of [`nodalia_splash::preference::STAYS`].
    pub banner_stay: u64,
    /// Whether the scene tree and the project's files are shown.
    pub scene_dock: bool,
    /// Whether the inspector is shown.
    pub inspector: bool,
    /// Whether the two docks trade sides.
    pub docks_swapped: bool,
    /// Whether the game's speed is shown while it plays.
    pub performance: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: ThemePreference::System,
            scale: 100,
            ndl_controls: true,
            loading_banner: true,
            banner_stay: 0,
            scene_dock: true,
            inspector: true,
            docks_swapped: false,
            performance: false,
        }
    }
}

impl Settings {
    /// The settings in `text`: `key = value` lines, `#` comments; anything else is skipped.
    pub fn parse(text: &str) -> Settings {
        let mut settings = Settings::default();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim().to_ascii_lowercase();
            match key.trim().to_ascii_lowercase().as_str() {
                "theme" => match value.as_str() {
                    "system" => settings.theme = ThemePreference::System,
                    "light" => settings.theme = ThemePreference::Light,
                    "dark" => settings.theme = ThemePreference::Dark,
                    _ => {}
                },
                "window_controls" => match value.as_str() {
                    "nodalia" => settings.ndl_controls = true,
                    "desktop" => settings.ndl_controls = false,
                    _ => {}
                },
                "loading_banner" => match value.as_str() {
                    "on" => settings.loading_banner = true,
                    "off" => settings.loading_banner = false,
                    _ => {}
                },
                "interface_scale" => {
                    settings.scale = value
                        .parse()
                        .ok()
                        .filter(|n| SCALES.contains(n))
                        .unwrap_or(100);
                }
                "scene_dock" => settings.scene_dock = value != "off",
                "inspector" => settings.inspector = value != "off",
                "docks" => settings.docks_swapped = value == "swapped",
                "performance" => settings.performance = value == "on",
                "loading_banner_stay" => {
                    settings.banner_stay = value
                        .parse()
                        .ok()
                        .filter(|s| STAYS.contains(s))
                        .unwrap_or_default();
                }
                _ => {}
            }
        }
        settings
    }

    /// The settings as the text of the file.
    pub fn to_text(self) -> String {
        let theme = match self.theme {
            ThemePreference::System => "system",
            ThemePreference::Light => "light",
            ThemePreference::Dark => "dark",
        };
        let controls = if self.ndl_controls {
            "nodalia"
        } else {
            "desktop"
        };
        let banner = if self.loading_banner { "on" } else { "off" };
        let shown = |on: bool| if on { "on" } else { "off" };
        let (scene, inspector) = (shown(self.scene_dock), shown(self.inspector));
        let docks = if self.docks_swapped {
            "swapped"
        } else {
            "usual"
        };
        let performance = shown(self.performance);
        format!(
            "# Orbe editor settings\ntheme = {theme}\ninterface_scale = {}\nwindow_controls = {controls}\nloading_banner = {banner}\nloading_banner_stay = {}\nscene_dock = {scene}\ninspector = {inspector}\ndocks = {docks}\nperformance = {performance}\n",
            self.scale, self.banner_stay
        )
    }

    /// Where the file lives: `orbe/studio.ini` in the configuration folder of the platform.
    pub fn default_path() -> Option<PathBuf> {
        let beside = std::env::current_exe()
            .ok()
            .and_then(|exe| portable_folder(exe.parent()?));
        if let Some(folder) = beside {
            return Some(folder.join("studio.ini"));
        }
        let base = if cfg!(windows) {
            std::env::var_os("APPDATA").map(PathBuf::from)
        } else if cfg!(target_os = "macos") {
            std::env::var_os("HOME")
                .map(|h| PathBuf::from(h).join("Library").join("Application Support"))
        } else {
            std::env::var_os("XDG_CONFIG_HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        };
        base.filter(|b| b.is_absolute())
            .map(|b| b.join("orbe").join("studio.ini"))
    }

    /// The settings stored at `path`, or the defaults.
    pub fn load(path: &Path) -> Settings {
        let too_big = std::fs::metadata(path).map_or(true, |m| m.len() > MAX_BYTES);
        if too_big {
            return Settings::default();
        }
        std::fs::read_to_string(path).map_or_else(|_| Settings::default(), |t| Settings::parse(&t))
    }

    /// Writes the settings to `path` without ever leaving a half-written file.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temp = path.with_extension("ini.tmp");
        std::fs::write(&temp, self.to_text())?;
        std::fs::rename(&temp, path)
    }
}

/// Where a portable copy keeps what it writes: `data` in the program's `folder`, when a file
/// named `_sc_` sits there.
pub fn portable_folder(folder: &Path) -> Option<PathBuf> {
    folder.join("_sc_").is_file().then(|| folder.join("data"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        for theme in [
            ThemePreference::System,
            ThemePreference::Light,
            ThemePreference::Dark,
        ] {
            for ndl_controls in [true, false] {
                for loading_banner in [true, false] {
                    for banner_stay in STAYS {
                        let s = Settings {
                            theme,
                            scale: 125,
                            ndl_controls,
                            loading_banner,
                            banner_stay,
                            scene_dock: false,
                            inspector: true,
                            docks_swapped: true,
                            performance: true,
                        };
                        assert_eq!(Settings::parse(&s.to_text()), s);
                    }
                }
            }
        }
    }

    #[test]
    fn odd_text_means_the_defaults() {
        let d = Settings::default();
        assert_eq!(Settings::parse(""), d);
        assert_eq!(Settings::parse("interface_scale = 0"), d);
        assert_eq!(
            Settings::parse("\u{0}\u{1}= = ==\ntheme\ntheme = purple\n"),
            d
        );
        assert_eq!(Settings::parse("# theme = dark\n"), d);
        assert_eq!(Settings::parse("loading_banner_stay = 9000\n"), d);
        assert_eq!(
            Settings::parse("  THEME =  Dark \n").theme,
            ThemePreference::Dark
        );
    }

    #[test]
    fn a_missing_or_huge_file_means_the_defaults_and_saving_creates_the_folder() {
        let dir = std::env::temp_dir().join(format!("orbe-settings-{}", std::process::id()));
        let path = dir.join("nested").join("studio.ini");
        assert_eq!(Settings::load(&path), Settings::default());
        let s = Settings {
            theme: ThemePreference::Light,
            ndl_controls: false,
            ..Settings::default()
        };
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
        std::fs::write(&path, "x".repeat(20_000)).unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
