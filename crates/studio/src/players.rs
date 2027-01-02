// SPDX-License-Identifier: MIT
//! The players of the other desktop systems. A package brings the player of its own system and the
//! web page; the rest are published with each release of Orbe, compressed, and brought the first
//! time a game is exported for them. One is kept only when it is what the release's checksums say.

use crate::i18n::{tr, tr_with};
use orbe_export::Target;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Where Orbe's releases are, and the only place a player is brought from.
const RELEASES: &str = "https://github.com/getnodalia/orbe/releases/download";
/// The most bytes read of a compressed player, of one laid out, and of a list of checksums.
const MOST_PACKED: u64 = 128 * 1024 * 1024;
const MOST_PLAYER: u64 = 512 * 1024 * 1024;
const MOST_SUMS: u64 = 64 * 1024;

/// Reads the address given, up to so many bytes, saying how much has come (from 0 to 100).
pub type Get<'a> = &'a dyn Fn(&str, u64, &dyn Fn(u8)) -> Result<Vec<u8>, String>;

/// The name `target`'s player is published under in the release of `version`, and that of the
/// list with its checksum. The web's is in every package, so it is not published.
fn published(target: Target, version: &str) -> Option<(String, &'static str)> {
    let (system, sums) = match target {
        Target::Linux => ("linux-x86_64", "SHA256SUMS"),
        Target::MacOs => ("macos-universal", "SHA256SUMS-macos"),
        Target::Windows => ("windows-x64", "SHA256SUMS-windows-x64"),
        Target::Web => return None,
    };
    Some((format!("orbe-{version}-player-{system}.gz"), sums))
}

/// Where the player of another system is kept under `folder`, for this version of Orbe.
pub fn kept(folder: &Path, target: Target) -> PathBuf {
    folder
        .join("players")
        .join(orbe_core::VERSION)
        .join(target.id())
        .join(target.player_file())
}

/// Brings `target`'s player with `get`, checks it and leaves it at `to`.
pub fn bring(target: Target, to: &Path, get: Get, progress: &dyn Fn(u8)) -> Result<(), String> {
    let version = orbe_core::VERSION;
    let (name, sums) = published(target, version)
        .ok_or_else(|| tr_with("The player is missing: {}", target.player_file()))?;
    let base = format!("{RELEASES}/v{version}");
    let list = get(&format!("{base}/{sums}"), MOST_SUMS, &|_| {})?;
    let wanted = checksum(&String::from_utf8_lossy(&list), &name)
        .ok_or_else(|| tr("This version of Orbe has no player for that system"))?;
    let packed = get(&format!("{base}/{name}"), MOST_PACKED, progress)?;
    if hex(&Sha256::digest(&packed)) != wanted {
        return Err(tr("The player that arrived is damaged; try again"));
    }
    let mut player = Vec::new();
    flate2::read::GzDecoder::new(packed.as_slice())
        .take(MOST_PLAYER)
        .read_to_end(&mut player)
        .map_err(|e| e.to_string())?;
    if !is_program_for(target, &player) {
        return Err(tr("The player that arrived is damaged; try again"));
    }
    let io = |e: std::io::Error| format!("{}: {e}", to.display());
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder).map_err(io)?;
    }
    let part = to.with_extension("part");
    let written = std::fs::write(&part, &player).and_then(|()| std::fs::rename(&part, to));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written.map_err(io)
}

/// The checksum of `name` in a list as `sha256sum` writes it, in small letters.
fn checksum(list: &str, name: &str) -> Option<String> {
    list.lines().find_map(|line| {
        let (sum, file) = line.split_once(char::is_whitespace)?;
        let file = file.trim().trim_start_matches('*');
        let sound = sum.len() == 64 && sum.chars().all(|c| c.is_ascii_hexdigit());
        (file == name && sound).then(|| sum.to_ascii_lowercase())
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether `bytes` begin like a program of `target`.
fn is_program_for(target: Target, bytes: &[u8]) -> bool {
    let marks: &[&[u8]] = match target {
        Target::Linux => &[b"\x7fELF"],
        Target::Windows => &[b"MZ"],
        // For both kinds of Mac at once, or for one.
        Target::MacOs => &[b"\xca\xfe\xba\xbe", b"\xcf\xfa\xed\xfe"],
        Target::Web => &[],
    };
    marks.iter().any(|m| bytes.starts_with(m))
}

/// Reads an address from the network.
pub fn from_network(url: &str, most: u64, progress: &dyn Fn(u8)) -> Result<Vec<u8>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_global(Some(Duration::from_secs(1200)))
        .http_status_as_error(false)
        .user_agent(format!("Orbe/{}", orbe_core::VERSION))
        .build()
        .into();
    let no_network =
        |e: ureq::Error| tr_with("The player could not be downloaded: {}", &e.to_string());
    let mut answer = agent.get(url).call().map_err(no_network)?;
    match answer.status().as_u16() {
        200 => {}
        404 => return Err(tr("This version of Orbe has no player for that system")),
        code => {
            return Err(tr_with(
                "The player could not be downloaded: {}",
                &code.to_string(),
            ))
        }
    }
    let total = answer.body().content_length().unwrap_or(0);
    if total > most {
        return Err(tr("The player that arrived is damaged; try again"));
    }
    let mut reader = answer.body_mut().with_config().limit(most).reader();
    let mut bytes = Vec::new();
    let mut part = vec![0; 64 * 1024];
    loop {
        let n = reader
            .read(&mut part)
            .map_err(|e| tr_with("The player could not be downloaded: {}", &e.to_string()))?;
        if n == 0 {
            return Ok(bytes);
        }
        bytes.extend_from_slice(part.get(..n).unwrap_or_default());
        if let Some(share) = (bytes.len() as u64 * 100).checked_div(total) {
            progress(share.min(100) as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn packed(bytes: &[u8]) -> Vec<u8> {
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(bytes).unwrap();
        gz.finish().unwrap()
    }

    fn place(tag: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("orbe-players-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    #[test]
    fn a_player_is_kept_once_it_matches_the_release() {
        let folder = place("ok");
        let to = kept(&folder, Target::Windows);
        let file = packed(b"MZ the player");
        let name = published(Target::Windows, orbe_core::VERSION).unwrap().0;
        let sums = format!("{}  {name}\n", hex(&Sha256::digest(&file)));
        let asked = std::cell::RefCell::new(Vec::new());
        let get = |url: &str, _: u64, progress: &dyn Fn(u8)| {
            asked.borrow_mut().push(url.to_string());
            progress(100);
            Ok(match url.ends_with(".gz") {
                true => file.clone(),
                false => sums.clone().into_bytes(),
            })
        };
        let seen = std::cell::Cell::new(0);
        bring(Target::Windows, &to, &get, &|p| seen.set(p)).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"MZ the player");
        assert_eq!(seen.get(), 100);
        assert!(asked
            .borrow()
            .iter()
            .all(|u| u.starts_with("https://github.com/getnodalia/orbe/releases/download/v")));
        // The web's player is not one to bring.
        assert!(bring(Target::Web, &to, &get, &|_| {}).is_err());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn what_does_not_match_is_not_kept() {
        let folder = place("bad");
        let to = kept(&folder, Target::Windows);
        let name = published(Target::Windows, orbe_core::VERSION).unwrap().0;
        let good = packed(b"MZ the player");
        let other = packed(b"\x7fELF for another system");
        let sum = |bytes: &[u8]| format!("{}  {name}\n", hex(&Sha256::digest(bytes)));
        for (file, sums) in [
            // Changed on the way, not in the list, for another system, not compressed.
            (good.clone(), sum(b"something else")),
            (good.clone(), "nothing here\n".to_string()),
            (other.clone(), sum(&other)),
            (b"MZ plain".to_vec(), sum(b"MZ plain")),
        ] {
            let get = |url: &str, _: u64, _: &dyn Fn(u8)| {
                Ok(match url.ends_with(".gz") {
                    true => file.clone(),
                    false => sums.clone().into_bytes(),
                })
            };
            assert!(bring(Target::Windows, &to, &get, &|_| {}).is_err());
            assert!(!to.exists());
        }
        let refused = |_: &str, _: u64, _: &dyn Fn(u8)| Err("no network".to_string());
        assert_eq!(
            bring(Target::Windows, &to, &refused, &|_| {}).unwrap_err(),
            "no network"
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// Answers one request with `head` and `body`, and gives the address to ask.
    fn answer(head: &'static str, body: Vec<u8>) -> String {
        use std::io::BufRead;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = server.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut lines = std::io::BufReader::new(stream.try_clone().unwrap()).lines();
            while lines.next().is_some_and(|l| !l.unwrap().is_empty()) {}
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 {head}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(&body);
        });
        format!("http://{at}/player.gz")
    }

    #[test]
    fn an_address_is_read_up_to_a_size_and_a_missing_one_says_so() {
        let body = vec![7u8; 300_000];
        let seen = std::cell::RefCell::new(Vec::new());
        let url = answer("200 OK", body.clone());
        let read = from_network(&url, 1 << 20, &|p| seen.borrow_mut().push(p));
        assert_eq!(read.unwrap(), body);
        let seen = seen.into_inner();
        assert!(seen.len() > 1 && seen.is_sorted() && seen.last() == Some(&100));
        assert!(from_network(&answer("200 OK", body), 1000, &|_| {}).is_err());
        assert_eq!(
            from_network(&answer("404 Not Found", Vec::new()), 1000, &|_| {}).unwrap_err(),
            "This version of Orbe has no player for that system"
        );
    }
}
