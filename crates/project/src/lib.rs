// SPDX-License-Identifier: MIT
//! Orbe's project file (`project.orb`, or `project.orbe` from earlier versions), a line-based text format that sits in a game's root folder:
//!
//! ```text
//! orbe_project 1
//! name = "My game"
//! main_scene = "res://level.orb"
//! deadzone = 0.3
//!
//! icon = "res://icon.png"
//! translations = "res://text.csv"  # or "res://es.po, res://fr.po"
//! theme = "res://ui/night.theme"  # what every control looks like
//!
//! [screen]
//! width = 1152
//! height = 648
//! grows = expand  # or fit, or free
//!
//! [buses]
//! Music = 0.8; echo 0.3 0.4 0.5; compressor -30 8 10 400 0 by Voices
//! Voices = 1; into Game
//!
//! [autoload]
//! Music = "res://music.orb"
//!
//! [input]
//! jump = Key:Space Pad:0
//! left = Key:ArrowLeft Key:A PadAxis:0-
//! ```
//!
//! The folder holding the file is what `res://` means. `name`, `main_scene` and `deadzone` are
//! optional; `[screen]` is the size the game is made for and what it does in a window of another
//! size ([`Grows`]); `[autoload]` lists scenes kept in the game whatever scene is
//! showing, each under its name; `[buses]` lists the sound buses as [`orbe_audio::Bus::to_text`]
//! writes them; `[input]` lists each action with the inputs that trigger it, written as
//! [`orbe_input::Input::to_text`] does. Blank lines and lines starting with `#` are ignored.
//! Nothing here panics: a bad file is a [`ProjectError`] naming the line.

mod screen;

pub use screen::{Fitted, Grows, Screen, SCREEN_SIDES};

use orbe_audio::Bus;
use orbe_core::{ResPath, Scheme, Variant};
use orbe_input::{Input, InputMap};
use std::fmt;
use std::path::{Path, PathBuf};

/// The file a project is described by, in its root folder.
pub const FILE_NAME: &str = "project.orb";
/// The project file's name in earlier versions; folders that have it still open.
pub const OLDER_FILE_NAME: &str = "project.orbe";

/// Whether `name` is a project file's name, current or older.
pub fn is_file_name(name: &str) -> bool {
    name == FILE_NAME || name == OLDER_FILE_NAME
}

/// The project file of `folder`: [`FILE_NAME`], or the older one when only that is there.
pub fn file_in(folder: &Path) -> PathBuf {
    let current = folder.join(FILE_NAME);
    let older = folder.join(OLDER_FILE_NAME);
    if !current.is_file() && older.is_file() {
        older
    } else {
        current
    }
}
/// The format version this crate writes and reads.
pub const FORMAT_VERSION: u32 = 1;
/// Largest project file accepted, in bytes.
pub const MAX_FILE_BYTES: usize = 1024 * 1024;
/// Longest project name, in characters.
pub const MAX_NAME_CHARS: usize = 128;
/// Longest action name, in bytes.
pub const MAX_ACTION_LEN: usize = 128;
/// Most sound buses a project names.
pub const MAX_BUSES: usize = 32;

fn add_bus(buses: &mut Vec<Bus>, bus: Bus) -> Result<(), String> {
    bus.check()?;
    if buses.iter().any(|b| b.name == bus.name) {
        return Err(format!("the bus `{}` is there twice", bus.name));
    }
    if buses.len() >= MAX_BUSES {
        return Err(format!("there are {MAX_BUSES} buses at most"));
    }
    buses.push(bus);
    Ok(())
}

/// Most autoloads a project names.
pub const MAX_AUTOLOADS: usize = 64;

/// Why a project file was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectError {
    /// The line, counted from 1; 0 when the whole file is at fault.
    pub line: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            f.write_str(&self.message)
        } else {
            write!(f, "line {}: {}", self.line, self.message)
        }
    }
}

impl std::error::Error for ProjectError {}

fn err(line: usize, message: impl Into<String>) -> ProjectError {
    ProjectError {
        line,
        message: message.into(),
    }
}

/// A game's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    /// What the game is called.
    pub name: String,
    /// The scene the game starts with, as a `res://` path.
    pub main_scene: Option<String>,
    /// The actions and what triggers them.
    pub input: InputMap,
    /// Scenes kept in the game whatever scene is showing: a node name and a `res://` path each.
    pub autoload: Vec<(String, String)>,
    /// The CSV file with the game's words in several languages, as a `res://` path.
    pub translations: Option<String>,
    /// The theme file every control takes when nothing nearer says otherwise, a `res://` path.
    pub theme: Option<String>,
    /// The picture the game is known by, a `res://` path.
    pub icon: Option<String>,
    /// The sound buses as a game starts with them (`[buses]`).
    pub buses: Vec<Bus>,
    /// The screen the game is made for (`[screen]`).
    pub screen: Screen,
}

/// Whether `name` can name an action: letters, digits, `_`, `.`, `-` and `/`, up to
/// [`MAX_ACTION_LEN`] bytes.
pub fn valid_action(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_ACTION_LEN
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-' | '/'))
}

/// The actions a new game starts with: the arrows and WASD, accept on Space and Enter, and
/// `click` on the primary mouse button.
pub fn default_input() -> InputMap {
    let mut map = InputMap::new();
    let bindings: [(&str, &[&str]); 5] = [
        ("ui_left", &["ArrowLeft", "A"]),
        ("ui_right", &["ArrowRight", "D"]),
        ("ui_up", &["ArrowUp", "W"]),
        ("ui_down", &["ArrowDown", "S"]),
        ("ui_accept", &["Space", "Enter"]),
    ];
    for (action, keys) in bindings {
        for key in keys {
            if let Some(code) = orbe_input::key_code(key) {
                // Five actions with two bindings each: the map refuses nothing.
                let _ = map.bind(action, Input::Key(code));
            }
        }
    }
    let _ = map.bind("click", Input::MouseButton(0));
    map
}

impl Default for Project {
    fn default() -> Project {
        Project {
            name: "Untitled".to_string(),
            main_scene: None,
            input: default_input(),
            autoload: Vec::new(),
            translations: None,
            theme: None,
            icon: None,
            buses: Vec::new(),
            screen: Screen::default(),
        }
    }
}

impl Project {
    /// The project as `project.orb` text. Parsing it gives back an equal project (an input
    /// that has no name, such as a key Orbe does not know, is left out).
    pub fn to_text(&self) -> String {
        let mut out = format!("orbe_project {FORMAT_VERSION}\n");
        out.push_str(&format!(
            "name = {}\n",
            Variant::from(self.name.as_str()).to_text()
        ));
        if let Some(scene) = &self.main_scene {
            out.push_str(&format!(
                "main_scene = {}\n",
                Variant::from(scene.as_str()).to_text()
            ));
        }
        if let Some(file) = &self.icon {
            out.push_str(&format!(
                "icon = {}\n",
                Variant::from(file.as_str()).to_text()
            ));
        }
        if let Some(file) = &self.translations {
            out.push_str(&format!(
                "translations = {}\n",
                Variant::from(file.as_str()).to_text()
            ));
        }
        if let Some(file) = &self.theme {
            out.push_str(&format!(
                "theme = {}\n",
                Variant::from(file.as_str()).to_text()
            ));
        }
        out.push_str(&format!("deadzone = {}\n", self.input.deadzone()));
        if !self.autoload.is_empty() {
            out.push_str("\n[autoload]\n");
            for (name, path) in &self.autoload {
                out.push_str(&format!(
                    "{name} = {}\n",
                    Variant::from(path.as_str()).to_text()
                ));
            }
        }
        if !self.buses.is_empty() {
            out.push_str("\n[buses]\n");
            for bus in &self.buses {
                out.push_str(&format!("{} = {}\n", bus.name, bus.to_text()));
            }
        }
        out.push_str(&self.screen.to_text());
        out.push_str("\n[input]\n");
        for action in self.input.actions() {
            let inputs: Vec<String> = self
                .input
                .bindings(action)
                .iter()
                .filter_map(Input::to_text)
                .collect();
            out.push_str(&format!("{action} = {}\n", inputs.join(" ")));
        }
        out
    }

    /// A project from the parts an editor holds: `main_scene` is empty for none, and each action
    /// comes with its inputs written as [`orbe_input::Input::to_text`] does, separated by spaces.
    /// The same rules as a file's apply, and the error names the setting at fault.
    pub fn from_parts(
        name: &str,
        main_scene: &str,
        deadzone: f32,
        actions: &[(String, String)],
        autoload: &[(String, String)],
    ) -> Result<Project, ProjectError> {
        let name = name.trim();
        check_name(name).map_err(|m| err(0, m))?;
        let main_scene = main_scene.trim();
        if !main_scene.is_empty() {
            check_main_scene(main_scene).map_err(|m| err(0, m))?;
        }
        check_deadzone(deadzone).map_err(|m| err(0, m))?;
        let mut project = Project {
            name: if name.is_empty() {
                "Untitled".to_string()
            } else {
                name.to_string()
            },
            main_scene: (!main_scene.is_empty()).then(|| main_scene.to_string()),
            input: InputMap::new(),
            autoload: Vec::new(),
            translations: None,
            theme: None,
            icon: None,
            buses: Vec::new(),
            screen: Screen::unsaid(),
        };
        for (global, path) in autoload {
            add_autoload(&mut project.autoload, global.trim(), path.trim())
                .map_err(|m| err(0, m))?;
        }
        project.input.set_deadzone(deadzone);
        for (action, inputs) in actions {
            if !valid_action(action) {
                return Err(err(0, format!("`{action}` is not a valid action name")));
            }
            for token in inputs.split_whitespace() {
                let input = Input::parse(token)
                    .ok_or_else(|| err(0, format!("{action}: `{token}` is not an input")))?;
                project
                    .input
                    .bind(action, input)
                    .map_err(|e| err(0, format!("{action}: {e}")))?;
            }
        }
        Ok(project)
    }

    /// Names the CSV file of the game's words, or none when `file` is blank.
    pub fn set_translations(&mut self, file: &str) -> Result<(), ProjectError> {
        let file = file.trim();
        if !file.is_empty() {
            check_translations(file).map_err(|m| err(0, m))?;
        }
        self.translations = (!file.is_empty()).then(|| file.to_string());
        Ok(())
    }

    /// Names the theme every control takes when nothing nearer says otherwise, or none when `file`
    /// is blank.
    pub fn set_theme(&mut self, file: &str) -> Result<(), ProjectError> {
        let file = file.trim();
        if !file.is_empty() {
            check_theme(file).map_err(|m| err(0, m))?;
        }
        self.theme = (!file.is_empty()).then(|| file.to_string());
        Ok(())
    }

    /// Names the picture the game is known by, or none when `file` is blank.
    pub fn set_icon(&mut self, file: &str) -> Result<(), ProjectError> {
        let file = file.trim();
        if !file.is_empty() {
            check_icon(file).map_err(|m| err(0, m))?;
        }
        self.icon = (!file.is_empty()).then(|| file.to_string());
        Ok(())
    }

    /// Sets the sound buses. Each name is given once and [`Bus::check`] finds nothing wrong.
    pub fn set_buses(&mut self, buses: &[Bus]) -> Result<(), ProjectError> {
        let mut kept = Vec::new();
        for bus in buses {
            let mut bus = bus.clone();
            bus.name = bus.name.trim().to_string();
            add_bus(&mut kept, bus).map_err(|m| err(0, m))?;
        }
        self.buses = kept;
        Ok(())
    }

    /// Sets the screen the game is made for.
    pub fn set_screen(&mut self, screen: Screen) -> Result<(), ProjectError> {
        screen.check().map_err(|m| err(0, m))?;
        self.screen = screen;
        Ok(())
    }

    /// Reads a project from `project.orb` text.
    pub fn from_text(text: &str) -> Result<Project, ProjectError> {
        if text.len() > MAX_FILE_BYTES {
            return Err(err(0, "the project file is too large"));
        }
        let mut lines = text
            .lines()
            .enumerate()
            .map(|(i, l)| (i + 1, l.trim()))
            .filter(|(_, l)| !l.is_empty() && !l.starts_with('#'));
        let (hl, header) = lines
            .next()
            .ok_or_else(|| err(0, "the project file is empty"))?;
        let version = header
            .strip_prefix("orbe_project")
            .map(str::trim)
            .ok_or_else(|| err(hl, "expected `orbe_project <version>`"))?;
        match version.parse::<u32>() {
            Ok(FORMAT_VERSION) => {}
            Ok(v) => {
                return Err(err(
                    hl,
                    format!("project format version {v} is not supported"),
                ))
            }
            Err(_) => return Err(err(hl, "the version must be a number")),
        }

        let mut project = Project {
            name: "Untitled".to_string(),
            main_scene: None,
            input: InputMap::new(),
            autoload: Vec::new(),
            translations: None,
            theme: None,
            icon: None,
            buses: Vec::new(),
            screen: Screen::unsaid(),
        };
        let mut in_input = false;
        let mut in_autoload = false;
        let mut in_buses = false;
        let mut in_screen = false;
        for (ln, line) in lines {
            if matches!(line, "[input]" | "[autoload]" | "[buses]" | "[screen]") {
                in_input = line == "[input]";
                in_autoload = line == "[autoload]";
                in_buses = line == "[buses]";
                in_screen = line == "[screen]";
                continue;
            }
            if line.starts_with('[') {
                return Err(err(ln, "unknown section"));
            }
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| err(ln, "expected `key = value`"))?;
            let (key, value) = (key.trim(), value.trim());
            if in_autoload {
                let path = string(value, ln)?;
                add_autoload(&mut project.autoload, key, &path).map_err(|m| err(ln, m))?;
                continue;
            }
            if in_buses {
                let bus = Bus::parse(key, value).map_err(|m| err(ln, m))?;
                add_bus(&mut project.buses, bus).map_err(|m| err(ln, m))?;
                continue;
            }
            if in_screen {
                project.screen.read(key, value).map_err(|m| err(ln, m))?;
                continue;
            }
            if in_input {
                if !valid_action(key) {
                    return Err(err(ln, "invalid action name"));
                }
                // An action with no inputs is kept out of the map, so it round-trips.
                for token in value.split_whitespace() {
                    let input = Input::parse(token)
                        .ok_or_else(|| err(ln, format!("`{token}` is not an input")))?;
                    project
                        .input
                        .bind(key, input)
                        .map_err(|e| err(ln, e.to_string()))?;
                }
                continue;
            }
            match key {
                "name" => {
                    let name = string(value, ln)?;
                    check_name(&name).map_err(|m| err(ln, m))?;
                    project.name = name;
                }
                "main_scene" => {
                    let scene = string(value, ln)?;
                    check_main_scene(&scene).map_err(|m| err(ln, m))?;
                    project.main_scene = Some(scene);
                }
                "translations" => {
                    let file = string(value, ln)?;
                    check_translations(&file).map_err(|m| err(ln, m))?;
                    project.translations = Some(file);
                }
                "theme" => {
                    let file = string(value, ln)?;
                    check_theme(&file).map_err(|m| err(ln, m))?;
                    project.theme = Some(file);
                }
                "icon" => {
                    let file = string(value, ln)?;
                    check_icon(&file).map_err(|m| err(ln, m))?;
                    project.icon = Some(file);
                }
                "deadzone" => {
                    let v: f32 = value
                        .parse()
                        .map_err(|_| err(ln, "the deadzone must be a number"))?;
                    check_deadzone(v).map_err(|m| err(ln, m))?;
                    project.input.set_deadzone(v);
                }
                _ => return Err(err(ln, format!("unknown setting `{key}`"))),
            }
        }
        Ok(project)
    }

    /// Reads the project in `folder`: `Ok(None)` when it has no project file.
    pub fn load(folder: &Path) -> Result<Option<Project>, ProjectError> {
        let file = file_in(folder);
        let len = match std::fs::metadata(&file) {
            Ok(m) if m.is_file() => m.len(),
            Ok(_) => return Ok(None),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(err(0, format!("{}: {e}", file.display()))),
        };
        if len > MAX_FILE_BYTES as u64 {
            return Err(err(0, format!("{}: the file is too large", file.display())));
        }
        let text = std::fs::read_to_string(&file)
            .map_err(|e| err(0, format!("{}: {e}", file.display())))?;
        Project::from_text(&text)
            .map(Some)
            .map_err(|e| ProjectError {
                line: e.line,
                message: format!("{}: {}", file.display(), e),
            })
    }

    /// Saves the project in `folder`: written beside the file first, then renamed.
    pub fn save(&self, folder: &Path) -> Result<PathBuf, ProjectError> {
        let file = file_in(folder);
        let tmp = file.with_extension("tmp");
        std::fs::write(&tmp, self.to_text())
            .and_then(|()| std::fs::rename(&tmp, &file))
            .map_err(|e| err(0, format!("{}: {e}", file.display())))?;
        Ok(file)
    }
}

/// Whether `name` can name an autoload's node.
pub fn valid_autoload(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_ACTION_LEN
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' '))
}

fn add_autoload(list: &mut Vec<(String, String)>, name: &str, path: &str) -> Result<(), String> {
    if !valid_autoload(name) {
        return Err(format!("`{name}` is not a valid autoload name"));
    }
    if list.iter().any(|(n, _)| n == name) {
        return Err(format!("the autoload `{name}` is there twice"));
    }
    if list.len() >= MAX_AUTOLOADS {
        return Err("too many autoloads".to_string());
    }
    match ResPath::parse(path) {
        Ok(p) if p.scheme() == Scheme::Res && !p.segments().is_empty() => {}
        _ => return Err(format!("{name}: an autoload is a `res://` path")),
    }
    list.push((name.to_string(), path.to_string()));
    Ok(())
}

fn check_name(name: &str) -> Result<(), &'static str> {
    if name.chars().count() > MAX_NAME_CHARS || name.chars().any(char::is_control) {
        return Err("invalid project name");
    }
    Ok(())
}

fn check_main_scene(scene: &str) -> Result<(), &'static str> {
    match ResPath::parse(scene) {
        Ok(p) if p.scheme() == Scheme::Res && !p.segments().is_empty() => Ok(()),
        _ => Err("main_scene must be a `res://` path"),
    }
}

/// The paths a `translations` value names, separated by commas.
pub fn translation_files(value: &str) -> impl Iterator<Item = &str> {
    value.split(',').map(str::trim).filter(|f| !f.is_empty())
}

fn check_translations(value: &str) -> Result<(), &'static str> {
    let is = |file: &str, extension: &str| {
        ResPath::parse(file).is_ok_and(|p| p.scheme() == Scheme::Res)
            && file.to_ascii_lowercase().ends_with(extension)
    };
    let files: Vec<&str> = translation_files(value).collect();
    match files.as_slice() {
        [one] if is(one, ".csv") => Ok(()),
        [_, ..] if files.iter().all(|f| is(f, ".po")) => Ok(()),
        _ => Err("translations must be a `res://` path to a .csv file, or to .po files"),
    }
}

fn check_theme(file: &str) -> Result<(), &'static str> {
    match ResPath::parse(file) {
        Ok(path)
            if path.scheme() == Scheme::Res && path.extension().as_deref() == Some("theme") =>
        {
            Ok(())
        }
        _ => Err("theme must be a `res://` path to a .theme file"),
    }
}

/// What an icon's file can end in.
pub const ICON_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "svg"];

fn check_icon(file: &str) -> Result<(), &'static str> {
    let ends = |path: &ResPath| {
        path.extension().is_some_and(|e| {
            ICON_EXTENSIONS
                .iter()
                .any(|known| e.eq_ignore_ascii_case(known))
        })
    };
    match ResPath::parse(file) {
        Ok(path) if path.scheme() == Scheme::Res && ends(&path) => Ok(()),
        _ => Err("icon must be a `res://` path to a PNG, JPEG, WebP or SVG picture"),
    }
}

fn check_deadzone(v: f32) -> Result<(), &'static str> {
    if (0.0..1.0).contains(&v) {
        Ok(())
    } else {
        Err("the deadzone must be from 0 up to 1")
    }
}

fn string(value: &str, line: usize) -> Result<String, ProjectError> {
    match Variant::parse(value) {
        Ok(Variant::Str(s)) => Ok(s),
        Ok(_) => Err(err(line, "expected a quoted string")),
        Err(e) => Err(err(line, e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translations_are_one_csv_or_po_files() {
        assert!(check_translations("res://a.csv").is_ok());
        assert!(check_translations("res://es.po, res://i18n/fr.po").is_ok());
        assert!(check_translations("res://a.csv, res://es.po").is_err());
        assert!(check_translations("es.po").is_err());
        assert!(check_translations(" , ").is_err());
        assert!(check_theme("res://ui/a.theme").is_ok());
        assert!(check_theme("ui/a.theme").is_err());
        assert!(check_theme("res://a.png").is_err());
    }

    #[test]
    fn the_buses_come_back_and_a_bad_one_is_refused() {
        let mut p = Project::default();
        let bus = |name: &str, text| Bus {
            name: name.into(),
            ..Bus::parse("a", text).unwrap()
        };
        let music = bus("Music", "0.5; into The game; echo 0.25 0.5 1; off reverb");
        p.set_buses(&[music, bus("The game", "1")]).unwrap();
        assert_eq!(Project::from_text(&p.to_text()), Ok(p.clone()));
        for bad in ["", "a=b", "a;b", "a\nb"] {
            assert!(p.set_buses(&[bus(bad, "1")]).is_err(), "{bad:?}");
        }
        assert!(p.set_buses(&[bus("A", "1"), bus(" A ", "1")]).is_err());
        assert!(Project::from_text("orbe_project 1\n[buses]\nA = 1; hum\n").is_err());
        assert_eq!(p.buses.len(), 2);
    }

    #[test]
    fn an_icon_is_a_picture_of_the_project() {
        let mut p = Project::default();
        for bad in ["icon.png", "res://icon.ico", "user://a.png", "res://"] {
            assert!(p.set_icon(bad).is_err(), "{bad}");
            let text = format!("orbe_project 1\nicon = \"{bad}\"\n");
            assert!(Project::from_text(&text).is_err(), "{bad}");
        }
        p.set_icon(" res://a/Icon.PNG ").unwrap();
        assert_eq!(p.icon.as_deref(), Some("res://a/Icon.PNG"));
        p.set_icon("").unwrap();
        assert_eq!(p.icon, None);
    }

    #[test]
    fn a_new_project_has_the_standard_actions_and_round_trips() {
        let mut p = Project {
            name: "Mi \"juego\" ñ".into(),
            main_scene: Some("res://levels/one.orbe".into()),
            translations: Some("res://words.csv".to_string()),
            theme: Some("res://ui/night.theme".to_string()),
            icon: Some("res://art/icon.png".to_string()),
            ..Project::default()
        };
        p.input.set_deadzone(0.35);
        let _ = p.input.bind(
            "pad_x",
            Input::PadAxis {
                axis: 2,
                negative: true,
            },
        );
        let back = Project::from_text(&p.to_text()).unwrap();
        assert_eq!(back, p);
        assert!(back.input.actions().any(|a| a == "ui_accept"));
    }

    #[test]
    fn a_hand_written_file_is_read() {
        let p = Project::from_text(
            "# a game\norbe_project 1\nname = \"Demo\"\n\n[input]\njump = Key:Space Pad:0\nfire = Mouse:0\n",
        )
        .unwrap();
        assert_eq!(p.name, "Demo");
        assert_eq!(p.main_scene, None);
        assert_eq!(p.input.bindings("jump").len(), 2);
        // Only what the file lists: a project does not get the standard actions behind its back.
        assert_eq!(p.input.actions().count(), 2);
    }

    #[test]
    fn bad_files_name_their_line() {
        for (text, line) in [
            ("", 0),
            ("orbe_scene 1\n", 1),
            ("orbe_project 9\n", 1),
            ("orbe_project x\n", 1),
            ("orbe_project 1\nname = 3\n", 2),
            ("orbe_project 1\nname = \"a\\u0007b\"\n", 2),
            ("orbe_project 1\nmain_scene = \"/etc/passwd\"\n", 2),
            ("orbe_project 1\nmain_scene = \"res://../x.orbe\"\n", 2),
            ("orbe_project 1\nmain_scene = \"user://x.orbe\"\n", 2),
            ("orbe_project 1\ndeadzone = 1\n", 2),
            ("orbe_project 1\ndeadzone = nan\n", 2),
            ("orbe_project 1\ncolour = 1\n", 2),
            ("orbe_project 1\n[audio]\n", 2),
            ("orbe_project 1\nname\n", 2),
            ("orbe_project 1\n[input]\nbad name = Key:A\n", 3),
            ("orbe_project 1\n[input]\na = Key:Nope\n", 3),
        ] {
            let e = Project::from_text(text).unwrap_err();
            assert_eq!(e.line, line, "{text:?}: {e}");
        }
    }

    #[test]
    fn parts_make_the_same_project_a_file_does_and_are_checked_the_same_way() {
        let actions = [
            ("jump".to_string(), "Key:Space Pad:0".to_string()),
            ("empty".to_string(), "  ".to_string()),
        ];
        let p = Project::from_parts(" Demo ", "res://a.orbe", 0.25, &actions, &[]).unwrap();
        assert_eq!(p.name, "Demo");
        assert_eq!(p.main_scene.as_deref(), Some("res://a.orbe"));
        assert_eq!(p.input.bindings("jump").len(), 2);
        // An action without inputs is left out, as in a file, so it round-trips.
        assert_eq!(Project::from_text(&p.to_text()).unwrap(), p);
        assert_eq!(p.input.actions().count(), 1);
        let none = Project::from_parts("", "", 0.0, &[], &[]).unwrap();
        assert_eq!((none.name.as_str(), none.main_scene), ("Untitled", None));
        for (name, scene, dead, action, inputs) in [
            ("a\u{7}b", "", 0.0, "x", ""),
            ("a", "/etc/passwd", 0.0, "x", ""),
            ("a", "", 1.0, "x", ""),
            ("a", "", f32::NAN, "x", ""),
            ("a", "", 0.0, "bad name", "Key:A"),
            ("a", "", 0.0, "x", "Key:Nope"),
        ] {
            let parts = [(action.to_string(), inputs.to_string())];
            assert!(
                Project::from_parts(name, scene, dead, &parts, &[]).is_err(),
                "{name:?} {scene:?} {dead} {action:?} {inputs:?}"
            );
        }
    }

    #[test]
    fn hostile_sizes_are_refused() {
        let big = format!("orbe_project 1\n{}", "#".repeat(MAX_FILE_BYTES));
        assert!(Project::from_text(&big).is_err());
        let long = format!(
            "orbe_project 1\nname = \"{}\"\n",
            "x".repeat(MAX_NAME_CHARS + 1)
        );
        assert!(Project::from_text(&long).is_err());
        // 65 distinct pad buttons cannot fit in 64 bindings.
        let mut over = String::from("orbe_project 1\n[input]\na =");
        for i in 0..=orbe_input::MAX_BINDINGS as u8 {
            over.push_str(&format!(" Pad:{i}"));
        }
        assert!(Project::from_text(&over).is_err());
    }

    #[test]
    fn the_folder_is_loaded_and_saved() {
        let dir = std::env::temp_dir().join(format!("orbe-project-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(Project::load(&dir), Ok(None));
        let p = Project::default();
        let file = p.save(&dir).unwrap();
        assert!(file.ends_with(FILE_NAME));
        assert_eq!(Project::load(&dir).unwrap(), Some(p));
        std::fs::write(dir.join(FILE_NAME), "nonsense").unwrap();
        let e = Project::load(&dir).unwrap_err();
        assert!(
            e.message.contains(FILE_NAME) && e.message.contains("line 1"),
            "{e}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn autoloads_come_back_and_bad_ones_are_refused() {
        let text = "orbe_project 1\n[autoload]\nMusic = \"res://music.orbe\"\n\
                    Save = \"res://save.orbe\"\n[input]\n";
        let p = Project::from_text(text).unwrap();
        assert_eq!(p.autoload.len(), 2);
        assert_eq!(p.autoload[0].0, "Music");
        assert_eq!(Project::from_text(&p.to_text()).unwrap(), p);
        for bad in [
            "a/b = \"res://x.orbe\"",
            "A = \"x.orbe\"",
            "A = \"res://x.orbe\"\nA = \"res://y.orbe\"",
        ] {
            let text = format!("orbe_project 1\n[autoload]\n{bad}\n");
            assert!(Project::from_text(&text).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_folder_saved_under_the_older_name_still_opens_and_saves_there() {
        let dir = std::env::temp_dir().join(format!("orbe-older-project-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let project = Project::default();
        let current = project.save(&dir).unwrap();
        assert_eq!(current, dir.join("project.orb"));
        std::fs::rename(&current, dir.join(OLDER_FILE_NAME)).unwrap();
        assert_eq!(Project::load(&dir).unwrap(), Some(project.clone()));
        assert_eq!(project.save(&dir).unwrap(), dir.join(OLDER_FILE_NAME));
        assert!(!dir.join(FILE_NAME).exists());
        std::fs::remove_dir_all(&dir).ok();
    }
}
