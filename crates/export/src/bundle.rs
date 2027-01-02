// SPDX-License-Identifier: MIT
//! Games that travel in a zip: a Mac app, and a Linux program made on Windows. A zip keeps a
//! program runnable whatever system wrote it.
//!
//! A Mac app carries the game among its resources, and is signed once it is put together: see
//! [`crate::sign`].

use crate::embed::{embedded_pack, game_bytes};
use crate::pack::Pack;
use crate::sign::{seal, sign, Sealed, SEAL};
use crate::zip::Zip;
use crate::{ExportError, Icon, Target};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

/// The game's file inside a Mac app, from the folder its player is in.
const IN_APP: &str = "../Resources/game.orbepack";
/// The player inside a Mac app.
const PROGRAM: &str = "orbe-player";
/// The game's icon inside a Mac app.
const ICON: &str = "game.icns";
/// The oldest macOS the player runs on.
const OLDEST_MACOS: &str = "11.0";

/// The game that goes with the program at `program`: the pack it carries, or the one in the Mac
/// app it is in. `Ok(None)` when there is neither.
pub fn game_of(program: &Path) -> Result<Option<Pack>, ExportError> {
    if let Some(pack) = embedded_pack(program)? {
        return Ok(Some(pack));
    }
    let Some(file) = program.parent().map(|folder| folder.join(IN_APP)) else {
        return Ok(None);
    };
    if !file.is_file() {
        return Ok(None);
    }
    Pack::load(&file).map(Some)
}

/// Writes a zip with one program in it: the game called `name`, made of `player` and `pack`.
pub fn export_zipped(
    target: Target,
    player: &Path,
    pack: &Pack,
    name: &str,
    out: &Path,
) -> Result<(), ExportError> {
    let bytes = game_bytes(target, player, pack)?;
    write(out, |zip| zip.add(&target.program_file(name), &bytes, true))
}

/// Writes a zip with `name`.app in it: the Mac `player` and the game.
pub fn export_mac(player: &Path, pack: &Pack, name: &str, out: &Path) -> Result<(), ExportError> {
    if embedded_pack(player)?.is_some() {
        return Err(ExportError::new(format!(
            "{} already carries a game",
            player.display()
        )));
    }
    let program = std::fs::read(player)
        .map_err(|e| ExportError::new(format!("{}: {e}", player.display())))?;
    let game = pack.to_bytes()?;
    let icon = Icon::shown(pack)?.icns()?;
    let info = info(name);
    let seal = seal(&[
        (&format!("Resources/{ICON}"), icon.as_slice()),
        ("Resources/game.orbepack", game.as_slice()),
    ]);
    let program = sign(
        &program,
        &Sealed {
            identifier: &identifier(name),
            info: info.as_bytes(),
            seal: seal.as_bytes(),
        },
    )?;
    write(out, |zip| {
        let inside = |rest: &str| format!("{name}.app/Contents/{rest}");
        zip.add(&inside("Info.plist"), info.as_bytes(), false)?;
        zip.add(&inside("PkgInfo"), b"APPL????", false)?;
        zip.add(&inside(&format!("MacOS/{PROGRAM}")), &program, true)?;
        zip.add(&inside(&format!("Resources/{ICON}")), &icon, false)?;
        zip.add(&inside("Resources/game.orbepack"), &game, false)?;
        zip.add(&inside(SEAL), seal.as_bytes(), false)
    })
}

/// Fills the zip at `out`, which is only there once it is whole.
fn write(
    out: &Path,
    fill: impl FnOnce(&mut Zip<BufWriter<File>>) -> Result<(), ExportError>,
) -> Result<(), ExportError> {
    let named = |e: String| ExportError::new(format!("{}: {e}", out.display()));
    let part: PathBuf = out.with_extension("part");
    let result = (|| {
        let file = File::create(&part).map_err(|e| named(e.to_string()))?;
        let mut zip = Zip::new(BufWriter::new(file));
        fill(&mut zip)?;
        zip.finish()?;
        std::fs::rename(&part, out).map_err(|e| named(e.to_string()))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

/// What macOS reads about the app.
fn info(name: &str) -> String {
    let shown = escaped(name);
    let id = identifier(name);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleDisplayName</key><string>{shown}</string>
  <key>CFBundleName</key><string>{shown}</string>
  <key>CFBundleExecutable</key><string>{PROGRAM}</string>
  <key>CFBundleIconFile</key><string>{ICON}</string>
  <key>CFBundleIdentifier</key><string>{id}</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.games</string>
  <key>LSMinimumSystemVersion</key><string>{OLDEST_MACOS}</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSPrincipalClass</key><string>NSApplication</string>
</dict>
</plist>
"#
    )
}

/// `text` as XML text.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// An identifier of the game's own. The letters it cannot hold count too, so that two games
/// whose names differ only in them are not taken for one.
fn identifier(name: &str) -> String {
    let plain: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(32)
        .collect::<String>()
        .to_ascii_lowercase();
    let mark = crate::crc::crc32(name.as_bytes());
    format!("game.orbe.g{plain}{mark:08x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(tag: &str) -> (PathBuf, PathBuf, Pack) {
        let dir = std::env::temp_dir().join(format!("orbe-bundle-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let player = dir.join("player");
        std::fs::write(&player, b"signed program, long enough").unwrap();
        let mut pack = Pack::new();
        pack.insert("project.orb", b"orbe_project 1\n".to_vec())
            .unwrap();
        (dir, player, pack)
    }

    fn holds(bytes: &[u8], what: &[u8]) -> bool {
        bytes.windows(what.len()).any(|w| w == what)
    }

    #[test]
    fn a_mac_app_is_signed_with_its_files_and_finds_its_game() {
        let (dir, player, pack) = setting("mac");
        let out = dir.join("no.zip");
        assert!(export_mac(&player, &pack, "no", &out).is_err());
        assert!(!out.exists());
        std::fs::write(&player, crate::sign::tests::program(true)).unwrap();
        let out = dir.join("Nave.zip");
        export_mac(&player, &pack, "Nave", &out).unwrap();
        let zip = std::fs::read(&out).unwrap();
        for name in [
            "MacOS/orbe-player",
            "Resources/game.orbepack",
            "Resources/game.icns",
            "Info.plist",
            "_CodeSignature/CodeResources",
        ] {
            let name = format!("Nave.app/Contents/{name}");
            assert!(holds(&zip, name.as_bytes()), "{name}");
        }
        assert!(!holds(&zip, crate::embed::TRAILER_MAGIC));
        assert!(!dir.join("Nave.part").exists());

        // Laid out on the disk as the zip has it, the player finds its game.
        let contents = dir.join("Nave.app/Contents");
        std::fs::create_dir_all(contents.join("MacOS")).unwrap();
        let program = contents.join("MacOS/orbe-player");
        std::fs::copy(&player, &program).unwrap();
        assert_eq!(game_of(&program).unwrap(), None);
        std::fs::create_dir_all(contents.join("Resources")).unwrap();
        let game = contents.join("Resources/game.orbepack");
        std::fs::write(&game, pack.to_bytes().unwrap()).unwrap();
        assert_eq!(game_of(&program).unwrap(), Some(pack));
        std::fs::write(&game, b"damaged").unwrap();
        assert!(game_of(&program).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_linux_game_in_a_zip_carries_its_pack() {
        let (dir, player, pack) = setting("linux");
        let out = dir.join("nave.zip");
        export_zipped(Target::Linux, &player, &pack, "nave", &out).unwrap();
        assert!(holds(
            &std::fs::read(&out).unwrap(),
            crate::embed::TRAILER_MAGIC
        ));
        // A game is not a player, and a missing player leaves nothing behind.
        let game = dir.join("game");
        crate::export_executable(Target::Linux, &player, &pack, &game).unwrap();
        for bad in [game, dir.join("missing")] {
            let to = dir.join("no.zip");
            assert!(export_zipped(Target::Linux, &bad, &pack, "no", &to).is_err());
            assert!(export_mac(&bad, &pack, "no", &to).is_err());
            assert!(!to.exists() && !dir.join("no.part").exists());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_name_of_a_game_cannot_break_what_macos_reads() {
        let text = info("Tom & <Jerry>");
        assert!(text.contains("<string>Tom &amp; &lt;Jerry&gt;</string>"));
        assert_ne!(identifier("ñu"), identifier("üu"));
        assert!(identifier("ñu")
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.'));
    }
}
