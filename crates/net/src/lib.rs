// SPDX-License-Identifier: MIT
//! Multiplayer for a game: one player hosts, the others join it, and they send each other values.
//!
//! Everything goes over TCP, so it arrives whole and in order. The host has the number 1 and
//! passes messages between the others, each stamped with the number of the connection it really
//! came from. Nothing here waits: [`Net::poll`] takes what has arrived and sends what is queued.
//! Whatever arrives is taken as hostile: sizes are bounded and a connection that breaks the
//! rules is dropped. Nothing is encrypted or authenticated, so a game must not trust a peer.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod http;
#[cfg(target_arch = "wasm32")]
mod page;

use orbe_core::Variant;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::Duration;

/// The host's number.
pub const HOST: u32 = 1;
/// Most players that may join one host.
pub const MAX_PEERS: usize = 32;
/// Most bytes of one message's text.
pub const MAX_MESSAGE: usize = 64 * 1024;
/// Most bytes waiting to leave on one connection before it is given up on.
const MAX_QUEUED: usize = 4 << 20;
/// Most messages taken from one connection at a time.
const MAX_PER_POLL: usize = 256;
/// How long joining may take.
const PATIENCE: Duration = Duration::from_secs(10);
/// Most connections being joined at once by one poll.
const MAX_ACCEPTS: usize = 8;

const WELCOME: u8 = 0;
const JOINED: u8 = 1;
const LEFT: u8 = 2;
const DATA: u8 = 3;

/// Something that happened on the network.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Joining worked; the number is this player's.
    Connected(u32),
    /// Joining did not work.
    Failed(String),
    /// The host is gone.
    Disconnected,
    /// A player arrived.
    Joined(u32),
    /// A player left.
    Left(u32),
    /// A value another player sent.
    Message {
        /// Who sent it.
        from: u32,
        /// What was sent.
        data: Variant,
    },
}

/// One frame as it travels: a length, a kind and what follows.
fn frame(kind: u8, parts: &[&[u8]]) -> Vec<u8> {
    let length = 1 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut out = Vec::with_capacity(4 + length);
    out.extend_from_slice(&(length as u32).to_le_bytes());
    out.push(kind);
    for p in parts {
        out.extend_from_slice(p);
    }
    out
}

fn number(bytes: &[u8]) -> Option<(u32, &[u8])> {
    let (head, rest) = bytes.split_first_chunk::<4>()?;
    Some((u32::from_le_bytes(*head), rest))
}

struct Line {
    stream: TcpStream,
    arrived: Vec<u8>,
    leaving: Vec<u8>,
    broken: bool,
}

impl Line {
    fn new(stream: TcpStream) -> std::io::Result<Line> {
        stream.set_nonblocking(true)?;
        stream.set_nodelay(true)?;
        Ok(Line {
            stream,
            arrived: Vec::new(),
            leaving: Vec::new(),
            broken: false,
        })
    }

    fn queue(&mut self, bytes: &[u8]) {
        if self.leaving.len().saturating_add(bytes.len()) > MAX_QUEUED {
            self.broken = true;
        } else {
            self.leaving.extend_from_slice(bytes);
        }
    }

    fn flush(&mut self) {
        while !self.leaving.is_empty() && !self.broken {
            match self.stream.write(&self.leaving) {
                Ok(0) => self.broken = true,
                Ok(n) => {
                    self.leaving.drain(..n.min(self.leaving.len()));
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => self.broken = true,
            }
        }
    }

    /// The whole frames that have arrived, at most [`MAX_PER_POLL`].
    fn receive(&mut self) -> Vec<(u8, Vec<u8>)> {
        let mut chunk = [0u8; 4096];
        // Never more buffered than a few messages' worth.
        while self.arrived.len() < 4 * MAX_MESSAGE && !self.broken {
            match self.stream.read(&mut chunk) {
                Ok(0) => self.broken = true,
                Ok(n) => self
                    .arrived
                    .extend_from_slice(chunk.get(..n).unwrap_or_default()),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => self.broken = true,
            }
        }
        let mut out = Vec::new();
        let mut used = 0;
        while out.len() < MAX_PER_POLL {
            let Some((length, rest)) = self.arrived.get(used..).and_then(number) else {
                break;
            };
            let length = length as usize;
            if length == 0 || length > MAX_MESSAGE + 16 {
                self.broken = true;
                break;
            }
            let Some((&kind, body)) = rest.get(..length).and_then(<[u8]>::split_first) else {
                break;
            };
            out.push((kind, body.to_vec()));
            used += 4 + length;
        }
        self.arrived.drain(..used.min(self.arrived.len()));
        out
    }
}

fn read(body: &[u8]) -> Option<Variant> {
    Variant::parse(std::str::from_utf8(body).ok()?).ok()
}

enum Role {
    Alone,
    Host {
        listener: TcpListener,
        players: BTreeMap<u32, Line>,
        next: u32,
    },
    Joining(Receiver<Result<TcpStream, String>>),
    Guest {
        line: Line,
        id: u32,
        others: BTreeSet<u32>,
    },
}

/// A game's end of the network.
pub struct Net {
    role: Role,
}

impl Default for Net {
    fn default() -> Net {
        Net { role: Role::Alone }
    }
}

fn dial(address: &str, port: u16) -> Result<TcpStream, String> {
    let found: Vec<SocketAddr> = (address, port)
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .take(4)
        .collect();
    let mut last = "no such address".to_string();
    for to in found {
        match TcpStream::connect_timeout(&to, PATIENCE) {
            Ok(stream) => return Ok(stream),
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}

impl Net {
    /// Starts hosting on `port` (0 picks a free one) and says which port it is.
    pub fn host(&mut self, port: u16) -> Result<u16, String> {
        self.leave();
        let open = || {
            let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))?;
            listener.set_nonblocking(true)?;
            let port = listener.local_addr()?.port();
            std::io::Result::Ok((listener, port))
        };
        let (listener, port) = open().map_err(|e| e.to_string())?;
        self.role = Role::Host {
            listener,
            players: BTreeMap::new(),
            next: HOST + 1,
        };
        Ok(port)
    }

    /// Starts joining the host at `address`; [`Event::Connected`] or [`Event::Failed`] follows.
    pub fn join(&mut self, address: &str, port: u16) -> Result<(), String> {
        self.leave();
        if address.is_empty() || address.len() > 255 || port == 0 {
            return Err("an address and a port are needed".to_string());
        }
        let (tell, hear) = channel();
        let address = address.to_string();
        std::thread::Builder::new()
            .name("orbe-join".to_string())
            .spawn(move || {
                // Nobody listening any more is fine: the game gave up.
                let _ = tell.send(dial(&address, port));
            })
            .map_err(|e| e.to_string())?;
        self.role = Role::Joining(hear);
        Ok(())
    }

    /// Closes every connection.
    pub fn leave(&mut self) {
        self.role = Role::Alone;
    }

    /// This player's number: 1 when hosting, what the host gave when joined, 0 otherwise.
    pub fn id(&self) -> u32 {
        match &self.role {
            Role::Host { .. } => HOST,
            Role::Guest { id, .. } => *id,
            Role::Alone | Role::Joining(_) => 0,
        }
    }

    /// The numbers of the other players, in order.
    pub fn peers(&self) -> Vec<u32> {
        match &self.role {
            Role::Host { players, .. } => players.keys().copied().collect(),
            Role::Guest { others, .. } => others.iter().copied().collect(),
            Role::Alone | Role::Joining(_) => Vec::new(),
        }
    }

    /// Queues `data` for player `to`, or for every other player when `to` is `None`.
    pub fn send(&mut self, data: &Variant, to: Option<u32>) -> Result<(), String> {
        let text = data.to_text();
        if text.len() > MAX_MESSAGE {
            return Err("the message is too large".to_string());
        }
        let to = to.unwrap_or(0);
        match &mut self.role {
            Role::Host { players, .. } => {
                let bytes = frame(DATA, &[&HOST.to_le_bytes(), text.as_bytes()]);
                for (id, line) in players.iter_mut() {
                    if to == 0 || to == *id {
                        line.queue(&bytes);
                    }
                }
            }
            Role::Guest { line, id, .. } if *id != 0 => {
                line.queue(&frame(DATA, &[&to.to_le_bytes(), text.as_bytes()]));
            }
            _ => return Err("not connected".to_string()),
        }
        Ok(())
    }

    /// Takes in what has arrived, sends what is queued and says what happened.
    pub fn poll(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        match &mut self.role {
            Role::Alone => {}
            Role::Joining(hear) => {
                let joined = match hear.try_recv() {
                    Ok(result) => result,
                    Err(TryRecvError::Empty) => return events,
                    Err(TryRecvError::Disconnected) => Err("joining stopped".to_string()),
                };
                match joined.and_then(|s| Line::new(s).map_err(|e| e.to_string())) {
                    Ok(line) => {
                        self.role = Role::Guest {
                            line,
                            id: 0,
                            others: BTreeSet::new(),
                        };
                    }
                    Err(why) => {
                        self.role = Role::Alone;
                        events.push(Event::Failed(why));
                    }
                }
            }
            Role::Host {
                listener,
                players,
                next,
            } => serve(listener, players, next, &mut events),
            Role::Guest { line, id, others } => {
                line.flush();
                for (kind, body) in line.receive() {
                    let Some((n, rest)) = number(&body) else {
                        line.broken = true;
                        break;
                    };
                    match kind {
                        WELCOME if *id == 0 && n > HOST => {
                            *id = n;
                            events.push(Event::Connected(n));
                        }
                        JOINED if others.len() <= MAX_PEERS => {
                            if others.insert(n) {
                                events.push(Event::Joined(n));
                            }
                        }
                        LEFT => {
                            if others.remove(&n) {
                                events.push(Event::Left(n));
                            }
                        }
                        DATA => match read(rest) {
                            Some(data) => events.push(Event::Message { from: n, data }),
                            None => line.broken = true,
                        },
                        _ => line.broken = true,
                    }
                }
                if line.broken {
                    events.push(if *id == 0 {
                        Event::Failed("the host closed the connection".to_string())
                    } else {
                        Event::Disconnected
                    });
                    self.role = Role::Alone;
                }
            }
        }
        events
    }
}

fn serve(
    listener: &TcpListener,
    players: &mut BTreeMap<u32, Line>,
    next: &mut u32,
    events: &mut Vec<Event>,
) {
    for _ in 0..MAX_ACCEPTS {
        let Ok((stream, _)) = listener.accept() else {
            break;
        };
        // A full game turns the newcomer away by closing.
        if players.len() >= MAX_PEERS {
            continue;
        }
        let Ok(mut line) = Line::new(stream) else {
            continue;
        };
        let id = *next;
        *next = next.wrapping_add(1).max(HOST + 1);
        line.queue(&frame(WELCOME, &[&id.to_le_bytes()]));
        line.queue(&frame(JOINED, &[&HOST.to_le_bytes()]));
        for (&other, there) in players.iter_mut() {
            line.queue(&frame(JOINED, &[&other.to_le_bytes()]));
            there.queue(&frame(JOINED, &[&id.to_le_bytes()]));
        }
        players.insert(id, line);
        events.push(Event::Joined(id));
    }
    let mut relayed: Vec<(u32, u32, Vec<u8>)> = Vec::new();
    for (&id, line) in players.iter_mut() {
        for (kind, body) in line.receive() {
            let said = number(&body)
                .filter(|_| kind == DATA)
                .and_then(|(to, text)| Some((to, text, read(text)?)));
            let Some((to, text, data)) = said else {
                line.broken = true;
                break;
            };
            if to == 0 || to == HOST {
                events.push(Event::Message { from: id, data });
            }
            if to != HOST {
                relayed.push((id, to, frame(DATA, &[&id.to_le_bytes(), text])));
            }
        }
    }
    for (from, to, bytes) in relayed {
        for (&id, line) in players.iter_mut() {
            if id != from && (to == 0 || to == id) {
                line.queue(&bytes);
            }
        }
    }
    players.values_mut().for_each(Line::flush);
    let gone: Vec<u32> = players
        .iter()
        .filter(|(_, l)| l.broken)
        .map(|(&id, _)| id)
        .collect();
    for id in gone {
        players.remove(&id);
        for line in players.values_mut() {
            line.queue(&frame(LEFT, &[&id.to_le_bytes()]));
        }
        events.push(Event::Left(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Polls all ends until `want` events have been seen by each, or gives up.
    fn run(ends: &mut [&mut Net], want: &[usize]) -> Vec<Vec<Event>> {
        let mut seen: Vec<Vec<Event>> = ends.iter().map(|_| Vec::new()).collect();
        for _ in 0..2000 {
            for (end, list) in ends.iter_mut().zip(&mut seen) {
                list.extend(end.poll());
            }
            if seen.iter().zip(want).all(|(s, &n)| s.len() >= n) {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        seen
    }

    #[test]
    fn players_join_talk_through_the_host_and_leave() {
        let (mut host, mut a, mut b) = (Net::default(), Net::default(), Net::default());
        let port = host.host(0).unwrap();
        a.join("127.0.0.1", port).unwrap();
        let seen = run(&mut [&mut host, &mut a], &[1, 2]);
        assert_eq!(seen[0], [Event::Joined(2)]);
        assert_eq!(seen[1], [Event::Connected(2), Event::Joined(HOST)]);
        b.join("127.0.0.1", port).unwrap();
        run(&mut [&mut host, &mut a, &mut b], &[1, 1, 3]);
        assert_eq!(host.peers(), [2, 3]);
        assert_eq!(b.peers(), [HOST, 2]);

        a.send(&Variant::Str("hi all".into()), None).unwrap();
        b.send(&Variant::Int(7), Some(HOST)).unwrap();
        let seen = run(&mut [&mut host, &mut a, &mut b], &[2, 0, 1]);
        assert!(seen[0].contains(&Event::Message {
            from: 2,
            data: Variant::Str("hi all".into())
        }));
        assert!(seen[0].contains(&Event::Message {
            from: 3,
            data: Variant::Int(7)
        }));
        assert_eq!(seen[2].len(), 1);
        assert!(seen[1].is_empty(), "{seen:?}");

        b.leave();
        let seen = run(&mut [&mut host, &mut a], &[1, 1]);
        assert_eq!(seen[0], [Event::Left(3)]);
        assert_eq!(seen[1], [Event::Left(3)]);
        host.leave();
        let seen = run(&mut [&mut a], &[1]);
        assert_eq!(seen[0], [Event::Disconnected]);
        assert_eq!(a.id(), 0);
    }

    #[test]
    fn nonsense_from_a_stranger_drops_it_and_nothing_else() {
        let mut host = Net::default();
        let port = host.host(0).unwrap();
        let mut stranger = TcpStream::connect(("127.0.0.1", port)).unwrap();
        run(&mut [&mut host], &[1]);
        stranger.write_all(&[0xFF; 64]).unwrap();
        let seen = run(&mut [&mut host], &[1]);
        assert_eq!(seen[0], [Event::Left(2)]);
        assert!(host.send(&Variant::Nil, None).is_ok());
        assert!(Net::default().send(&Variant::Nil, None).is_err());
    }

    #[test]
    fn joining_nobody_fails() {
        let port = {
            let mut once = Net::default();
            once.host(0).unwrap()
        };
        let mut late = Net::default();
        late.join("127.0.0.1", port).unwrap();
        let seen = run(&mut [&mut late], &[1]);
        assert!(
            matches!(seen[0].first(), Some(Event::Failed(_))),
            "{seen:?}"
        );
    }
}
