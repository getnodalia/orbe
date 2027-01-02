// SPDX-License-Identifier: MIT
//! A game as one web page: the player's page with the game's pack written in it, so it opens with a
//! double click, from any server and in any site that takes a single file.
//!
//! The player's page is made once (`cargo run -p orbe-page`) and shipped beside the editor. It has
//! the player inside and marks where the game's name, its icon and its pack go.

use crate::pack::{Pack, MAX_PACK_BYTES};
use crate::{ExportError, Icon};
use std::path::Path;

/// The id of the element that carries the pack.
pub const GAME: &str = "orbe-game";
/// The id of the canvas the game is drawn on.
pub const CANVAS: &str = "orbe-canvas";
/// The id of the element that says how starting goes, taken away once the game runs.
pub const STATUS: &str = "orbe-status";
/// Where the player's page has the game's name.
pub const NAME_MARK: &str = "<!--orbe:name-->";
/// Where the player's page has the picture browsers show in its tab.
pub const ICON_MARK: &str = "<!--orbe:icon-->";
/// The side of that picture, in pixels.
const ICON_SIDE: u32 = 64;
/// Where the player's page has the game's pack.
pub const GAME_MARK: &str = "<!--orbe:game-->";
/// Largest player page read.
const MAX_PLAYER: u64 = 256 * 1024 * 1024;

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `bytes` as base64, which a page can hold as text.
pub fn to_base64(bytes: &[u8]) -> String {
    let letter = |n: u32| {
        let at = (n & 63) as usize;
        char::from(LETTERS.get(at).copied().unwrap_or(b'='))
    };
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let at = |i: usize| u32::from(group.get(i).copied().unwrap_or(0));
        let n = at(0) << 16 | at(1) << 8 | at(2);
        out.push(letter(n >> 18));
        out.push(letter(n >> 12));
        out.push(if group.len() > 1 { letter(n >> 6) } else { '=' });
        out.push(if group.len() > 2 { letter(n) } else { '=' });
    }
    out
}

/// The bytes `text` holds as base64, spaces aside; `None` when it is not base64.
pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut held, mut ended) = (0u32, 0u32, 0usize);
    for b in text.bytes().filter(|b| !b.is_ascii_whitespace()) {
        let value = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' if ended < 2 => {
                ended += 1;
                continue;
            }
            _ => return None,
        };
        if ended > 0 {
            return None;
        }
        bits = bits << 6 | u32::from(value);
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
            bits &= (1 << held) - 1;
        }
    }
    // One letter alone holds no byte, and what is left over must be nothing.
    (held < 6 && bits == 0).then_some(out)
}

/// Reads the pack a page carries, from the text of its [`GAME`] element.
pub fn read(text: &str) -> Result<Pack, ExportError> {
    if text.len() as u64 / 4 * 3 > MAX_PACK_BYTES + 3 {
        return Err(ExportError::new("the carried pack is too large"));
    }
    let bytes = from_base64(text).ok_or_else(|| ExportError::new("the carried pack is damaged"))?;
    Pack::from_bytes(&bytes)
}

fn escaped(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// The page of the game called `name`: `player`, the player's page, with `pack` in it.
pub fn with_game(player: &str, pack: &Pack, name: &str) -> Result<String, ExportError> {
    if player.matches(GAME_MARK).count() != 1 {
        return Err(ExportError::new("that is not the player's web page"));
    }
    let name = if name.trim().is_empty() { "Orbe" } else { name };
    let carried = format!(
        "<script id=\"{GAME}\" type=\"text/plain\">{}</script>",
        to_base64(&pack.to_bytes()?)
    );
    let icon = to_base64(&Icon::shown(pack)?.at(ICON_SIDE).png()?);
    Ok(player
        .replace(NAME_MARK, &escaped(name))
        .replacen(ICON_MARK, &format!("data:image/png;base64,{icon}"), 1)
        .replacen(GAME_MARK, &carried, 1))
}

/// Writes the page of the game called `name` to `out`, made from the player's page at `player`.
pub fn export_page(player: &Path, pack: &Pack, name: &str, out: &Path) -> Result<(), ExportError> {
    let told =
        |path: &Path, e: std::io::Error| ExportError::new(format!("{}: {e}", path.display()));
    let len = std::fs::metadata(player)
        .map_err(|e| told(player, e))?
        .len();
    if len > MAX_PLAYER {
        return Err(ExportError::new("that is not the player's web page"));
    }
    let shell = std::fs::read_to_string(player).map_err(|e| told(player, e))?;
    let page = with_game(&shell, pack, name)?;
    // Written aside and then moved over, so a failure leaves no half page.
    let aside = out.with_extension("part");
    std::fs::write(&aside, page)
        .and_then(|()| std::fs::rename(&aside, out))
        .map_err(|e| {
            let _ = std::fs::remove_file(&aside);
            told(out, e)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack() -> Pack {
        let mut pack = Pack::new();
        pack.insert("res://a.txt", b"hola".to_vec()).unwrap();
        pack.insert("res://b.bin", (0..=255).collect()).unwrap();
        pack
    }

    #[test]
    fn base64_is_the_usual_one_and_comes_back() {
        for (plain, text) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(to_base64(plain.as_bytes()), text);
            assert_eq!(from_base64(text).as_deref(), Some(plain.as_bytes()));
        }
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(from_base64(&to_base64(&all)), Some(all));
        assert_eq!(from_base64("Zm9v\n Zg==").as_deref(), Some(&b"foof"[..]));
        for bad in ["Z", "Zg=a", "Z*==", "Zh==", "===", "Zm9vY"] {
            assert_eq!(from_base64(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_page_carries_a_game_and_its_name() {
        let shell =
            format!("<title>{NAME_MARK}</title><h1>{NAME_MARK}</h1>{ICON_MARK}{GAME_MARK}<p>");
        let page = with_game(&shell, &pack(), "Tú & <yo>").unwrap();
        assert!(page.starts_with("<title>Tú &amp; &lt;yo&gt;</title><h1>Tú &amp;"));
        let (_, icon) = page.split_once("data:image/png;base64,").unwrap();
        let icon = from_base64(icon.split_once('<').unwrap().0).unwrap();
        assert_eq!(Icon::read(&icon).unwrap().side(), ICON_SIDE);
        let (_, rest) = page.split_once("type=\"text/plain\">").unwrap();
        let (carried, after) = rest.split_once("</script>").unwrap();
        assert_eq!(after, "<p>");
        let back = read(carried).unwrap();
        assert_eq!(back.get("res://a.txt"), Some(&b"hola"[..]));
        assert_eq!(back.len(), 2);
        // A page that already carries a game, or is something else, is refused.
        assert!(with_game(&page, &pack(), "x").is_err());
        assert!(with_game("<p>", &pack(), "x").is_err());
        assert!(with_game(&shell, &pack(), " ")
            .unwrap()
            .contains("<title>Orbe<"));
        assert!(read("Zm9v").is_err());
        assert!(read("no es base64").is_err());
    }

    #[test]
    fn a_failed_export_leaves_no_page() {
        let dir = std::env::temp_dir().join(format!("orbe-page-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (player, out) = (dir.join("player.html"), dir.join("game.html"));
        assert!(export_page(&player, &pack(), "x", &out).is_err());
        std::fs::write(&player, "nothing").unwrap();
        assert!(export_page(&player, &pack(), "x", &out).is_err());
        assert!(!out.exists());
        std::fs::write(&player, GAME_MARK).unwrap();
        export_page(&player, &pack(), "x", &out).unwrap();
        assert!(out.exists() && !dir.join("game.part").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
