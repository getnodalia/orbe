// SPDX-License-Identifier: MIT
//! A pack carried inside a program: the program's bytes, then the pack, then a 16-byte trailer
//! holding the pack's length and `ORBEEXE1`. The player looks at its own end for the trailer, so a
//! game is one file and needs nothing beside it.

use crate::pack::{Pack, MAX_PACK_BYTES};
use crate::target::Target;
use crate::{windows, ExportError, Icon};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

/// The last eight bytes of a program that carries a pack.
pub const TRAILER_MAGIC: &[u8; 8] = b"ORBEEXE1";
const TRAILER_LEN: u64 = 16;

/// Reads the pack carried by the program at `program`: `Ok(None)` when it carries none.
pub fn embedded_pack(program: &Path) -> Result<Option<Pack>, ExportError> {
    let io = |e: std::io::Error| ExportError::new(format!("{}: {e}", program.display()));
    let mut file = File::open(program).map_err(io)?;
    let total = file.metadata().map_err(io)?.len();
    if total < TRAILER_LEN {
        return Ok(None);
    }
    file.seek(SeekFrom::End(-(TRAILER_LEN as i64)))
        .map_err(io)?;
    let mut trailer = [0u8; TRAILER_LEN as usize];
    file.read_exact(&mut trailer).map_err(io)?;
    let (len_bytes, magic) = trailer.split_at(8);
    if magic != TRAILER_MAGIC {
        return Ok(None);
    }
    let len = u64::from_le_bytes(
        len_bytes
            .try_into()
            .map_err(|_| ExportError::new("bad trailer"))?,
    );
    if len > MAX_PACK_BYTES || len > total - TRAILER_LEN {
        return Err(ExportError::new("the carried pack is damaged"));
    }
    file.seek(SeekFrom::Start(total - TRAILER_LEN - len))
        .map_err(io)?;
    let mut bytes = vec![0u8; usize::try_from(len).map_err(|_| ExportError::new("too large"))?];
    file.read_exact(&mut bytes).map_err(io)?;
    Pack::from_bytes(&bytes).map(Some)
}

/// The bytes of `player`, with the game's icon in the one for Windows, followed by `pack` and the
/// trailer.
pub(crate) fn game_bytes(
    target: Target,
    player: &Path,
    pack: &Pack,
) -> Result<Vec<u8>, ExportError> {
    if embedded_pack(player)?.is_some() {
        return Err(ExportError::new(format!(
            "{} already carries a game",
            player.display()
        )));
    }
    let mut bytes = std::fs::read(player)
        .map_err(|e| ExportError::new(format!("{}: {e}", player.display())))?;
    // The other systems keep no icon inside a program; the game's window shows it.
    if let (Some(icon), Target::Windows) = (Icon::of_game(pack)?, target) {
        windows::put_icon(&mut bytes, &icon)?;
    }
    let game = pack.to_bytes()?;
    bytes.extend_from_slice(&game);
    bytes.extend_from_slice(&(game.len() as u64).to_le_bytes());
    bytes.extend_from_slice(TRAILER_MAGIC);
    Ok(bytes)
}

/// Writes the game made of `player`, the one for `target`, and `pack` to `out`, making it runnable
/// on Unix.
/// A player that already carries a pack is refused, so exporting twice never stacks packs.
pub fn export_executable(
    target: Target,
    player: &Path,
    pack: &Pack,
    out: &Path,
) -> Result<(), ExportError> {
    let bytes = game_bytes(target, player, pack)?;
    let io = |e: std::io::Error| ExportError::new(format!("{}: {e}", out.display()));
    let tmp = out.with_extension("part");
    let result = (|| {
        let mut dst = File::create(&tmp).map_err(io)?;
        dst.write_all(&bytes).map_err(io)?;
        dst.flush().map_err(io)?;
        drop(dst);
        make_runnable(&tmp).map_err(io)?;
        std::fs::rename(&tmp, out).map_err(io)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(unix)]
fn make_runnable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn make_runnable(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("orbe-embed-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_game_carries_its_pack_and_the_player_stays_intact() {
        let d = dir("ok");
        let player = d.join("player");
        std::fs::write(&player, b"\x7fELF fake player bytes").unwrap();
        let mut pack = Pack::new();
        pack.insert("project.orbe", b"orbe_project 1\n".to_vec())
            .unwrap();
        let out = d.join("game");
        export_executable(Target::Linux, &player, &pack, &out).unwrap();
        assert_eq!(embedded_pack(&out).unwrap(), Some(pack.clone()));
        assert_eq!(embedded_pack(&player).unwrap(), None);
        let bytes = std::fs::read(&out).unwrap();
        assert!(bytes.starts_with(b"\x7fELF fake player bytes"));
        assert!(!d.join("game.part").exists());
        // Exporting a game again would stack packs: refused.
        assert!(export_executable(Target::Linux, &out, &pack, &d.join("again")).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_bad_trailer_or_a_missing_player_is_an_error_not_a_panic() {
        let d = dir("bad");
        let short = d.join("short");
        std::fs::write(&short, b"tiny").unwrap();
        assert_eq!(embedded_pack(&short).unwrap(), None);
        // A trailer claiming more bytes than the file has.
        let lie = d.join("lie");
        let mut bytes = b"prog".to_vec();
        bytes.extend_from_slice(&u64::MAX.to_le_bytes());
        bytes.extend_from_slice(TRAILER_MAGIC);
        std::fs::write(&lie, &bytes).unwrap();
        assert!(embedded_pack(&lie).is_err());
        // A trailer over garbage.
        let junk = d.join("junk");
        let mut bytes = b"prog".to_vec();
        bytes.extend_from_slice(b"garbagegarbage");
        bytes.extend_from_slice(&14u64.to_le_bytes());
        bytes.extend_from_slice(TRAILER_MAGIC);
        std::fs::write(&junk, &bytes).unwrap();
        assert!(embedded_pack(&junk).is_err());
        assert!(embedded_pack(&d.join("missing")).is_err());
        let pack = Pack::new();
        assert!(
            export_executable(Target::Linux, &d.join("missing"), &pack, &d.join("out")).is_err()
        );
        assert!(!d.join("out").exists() && !d.join("out.part").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
