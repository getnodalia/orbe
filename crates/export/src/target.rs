// SPDX-License-Identifier: MIT
//! The platforms a game can be exported for.

/// A platform a game runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// Linux, x86-64.
    Linux,
    /// macOS.
    MacOs,
    /// Windows, x86-64.
    Windows,
}

impl Target {
    /// Every target, in the order the editor lists them.
    pub const ALL: [Target; 3] = [Target::Linux, Target::MacOs, Target::Windows];

    /// The platform this program is running on, when it is one of the targets.
    pub fn host() -> Option<Target> {
        if cfg!(target_os = "linux") {
            Some(Target::Linux)
        } else if cfg!(target_os = "macos") {
            Some(Target::MacOs)
        } else if cfg!(target_os = "windows") {
            Some(Target::Windows)
        } else {
            None
        }
    }

    /// The short name used in file names and on the command line.
    pub fn id(self) -> &'static str {
        match self {
            Target::Linux => "linux",
            Target::MacOs => "macos",
            Target::Windows => "windows",
        }
    }

    /// The target named `id`.
    pub fn from_id(id: &str) -> Option<Target> {
        Target::ALL.into_iter().find(|t| t.id() == id)
    }

    /// The name of the player program for this target, as it is shipped and installed.
    pub fn player_file(self) -> &'static str {
        match self {
            Target::Windows => "orbe-player.exe",
            _ => "orbe-player",
        }
    }

    /// The file name an exported game gets: the game's name made safe for a file name, with `.exe`
    /// on Windows. A name with nothing usable in it becomes `game`.
    pub fn game_file(self, name: &str) -> String {
        let mut stem: String = name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' || c == '.' || c == ' ' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        stem = stem
            .trim_matches(|c: char| c == '.' || c == ' ')
            .to_string();
        if stem.is_empty() || stem.chars().all(|c| c == '_') {
            stem = "game".to_string();
        }
        stem.truncate(stem.char_indices().nth(64).map_or(stem.len(), |(i, _)| i));
        match self {
            Target::Windows => format!("{stem}.exe"),
            _ => stem,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_names_are_made_safe() {
        for t in Target::ALL {
            assert_eq!(Target::from_id(t.id()), Some(t));
        }
        assert_eq!(Target::from_id("amiga"), None);
        assert_eq!(Target::Linux.game_file("My Game"), "My Game");
        assert_eq!(Target::Windows.game_file("My Game"), "My Game.exe");
        assert_eq!(
            Target::Linux.game_file("../../etc/passwd"),
            "_.._etc_passwd"
        );
        assert_eq!(Target::Linux.game_file("///"), "game");
        assert_eq!(Target::Linux.game_file(""), "game");
        assert_eq!(Target::Linux.game_file("  .. "), "game");
        assert_eq!(
            Target::Linux.game_file(&"é".repeat(200)).chars().count(),
            64
        );
        assert_eq!(Target::Windows.player_file(), "orbe-player.exe");
    }
}
