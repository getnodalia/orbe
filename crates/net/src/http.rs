// SPDX-License-Identifier: MIT
//! Web requests of a game: `http` and `https`, run aside so the game never waits.
//!
//! A reply is data from anyone: its size is bounded and it is handed back as text.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

/// Most requests under way at once.
pub const MAX_PENDING: usize = 8;
/// Most bytes of one reply, whatever a request asks for.
pub const MAX_BODY: u64 = 8 * 1024 * 1024;
/// How long a request may take when it does not say.
const TIMEOUT: Duration = Duration::from_secs(30);

/// What to ask for.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// An `http://` or `https://` address.
    pub url: String,
    /// What to send, as a `POST`; `None` asks with a `GET`.
    pub body: Option<String>,
    /// Most seconds it may take; zero or less takes thirty.
    pub timeout: f64,
    /// Most redirections followed.
    pub redirects: u32,
    /// Most bytes of the reply; zero takes [`MAX_BODY`].
    pub limit: u64,
}

/// What came back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    /// Whether a server answered and its answer could be read.
    pub ok: bool,
    /// The status of the answer, such as 200; zero when there was none.
    pub code: u16,
    /// The text of the answer, or why there was none.
    pub body: String,
}

/// The requests of one game, each known by the number its caller gave it.
pub struct Requests {
    send: Sender<(u64, Reply)>,
    got: Receiver<(u64, Reply)>,
    pending: usize,
}

impl Default for Requests {
    fn default() -> Self {
        let (send, got) = channel();
        Requests {
            send,
            got,
            pending: 0,
        }
    }
}

impl Requests {
    /// Starts `request`; [`Requests::poll`] hands its reply back with `id`.
    pub fn start(&mut self, id: u64, request: Request) -> Result<(), String> {
        let url = request.url.to_ascii_lowercase();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err("only http and https addresses".to_string());
        }
        if self.pending >= MAX_PENDING {
            return Err("too many requests at once".to_string());
        }
        let send = self.send.clone();
        std::thread::Builder::new()
            .name("orbe-http".to_string())
            .spawn(move || {
                // Nobody waits for it once the game is over.
                let _ = send.send((id, fetch(&request)));
            })
            .map_err(|e| e.to_string())?;
        self.pending += 1;
        Ok(())
    }

    /// The replies that have arrived since the last call.
    pub fn poll(&mut self) -> Vec<(u64, Reply)> {
        let replies: Vec<_> = self.got.try_iter().collect();
        self.pending = self.pending.saturating_sub(replies.len());
        replies
    }
}

fn fetch(request: &Request) -> Reply {
    ask(request).unwrap_or_else(|why| Reply {
        ok: false,
        code: 0,
        body: why.to_string(),
    })
}

fn ask(request: &Request) -> Result<Reply, ureq::Error> {
    let timeout = Duration::try_from_secs_f64(request.timeout)
        .ok()
        .filter(|t| !t.is_zero())
        .unwrap_or(TIMEOUT);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .max_redirects(request.redirects)
        // A 404 is an answer the game may want to read.
        .http_status_as_error(false)
        .build()
        .into();
    let mut response = match &request.body {
        Some(body) => agent
            .post(&request.url)
            .header("content-type", "application/json")
            .send(body.as_str())?,
        None => agent.get(&request.url).call()?,
    };
    let limit = match request.limit {
        0 => MAX_BODY,
        n => n.min(MAX_BODY),
    };
    let bytes = response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()?;
    Ok(Reply {
        ok: true,
        code: response.status().as_u16(),
        body: String::from_utf8_lossy(&bytes).into_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Answers one request with `answer` and hands back what was asked.
    fn server(answer: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/score", listener.local_addr().unwrap());
        let asked = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut seen = Vec::new();
            let mut part = [0; 1024];
            // Until the headers, and the body of a POST after them, have all come.
            loop {
                let n = stream.read(&mut part).unwrap();
                seen.extend_from_slice(&part[..n]);
                let text = String::from_utf8_lossy(&seen);
                if n == 0
                    || (text.contains("\r\n\r\n") && !text.starts_with("POST"))
                    || text.ends_with('}')
                {
                    break;
                }
            }
            stream.write_all(answer.as_bytes()).unwrap();
            String::from_utf8_lossy(&seen).into_owned()
        });
        (url, asked)
    }

    fn wait(requests: &mut Requests) -> (u64, Reply) {
        for _ in 0..500 {
            if let Some(reply) = requests.poll().pop() {
                return reply;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("no reply");
    }

    fn request(url: &str, body: Option<&str>) -> Request {
        Request {
            url: url.to_string(),
            body: body.map(str::to_string),
            timeout: 10.0,
            redirects: 8,
            limit: 0,
        }
    }

    #[test]
    fn a_reply_comes_back_with_its_number_and_status() {
        let (url, asked) = server("HTTP/1.1 404 No\r\ncontent-length: 4\r\n\r\nnone");
        let mut requests = Requests::default();
        requests
            .start(7, request(&url, Some("{\"score\":3}")))
            .unwrap();
        let (id, reply) = wait(&mut requests);
        assert_eq!((id, reply.ok, reply.code), (7, true, 404));
        assert_eq!(reply.body, "none");
        let asked = asked.join().unwrap();
        assert!(asked.starts_with("POST /score") && asked.ends_with("{\"score\":3}"));
    }

    #[test]
    fn what_cannot_be_had_says_why_and_other_schemes_are_refused() {
        let mut requests = Requests::default();
        assert!(requests
            .start(1, request("file:///etc/passwd", None))
            .is_err());
        let (url, _asked) = server("HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\nfar too big");
        let small = Request {
            limit: 3,
            ..request(&url, None)
        };
        requests.start(2, small).unwrap();
        let (_, reply) = wait(&mut requests);
        assert!(!reply.ok && !reply.body.is_empty());
    }
}
