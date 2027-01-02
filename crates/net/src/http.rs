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

/// Most headers a request adds.
pub const MAX_HEADERS: usize = 16;
/// The methods a request may use.
pub const METHODS: [&str; 6] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD"];

/// What to ask for.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// An `http://` or `https://` address.
    pub url: String,
    /// What to send; `None` sends nothing.
    pub body: Option<String>,
    /// One of [`METHODS`]; `None` is `POST` with a body and `GET` without.
    pub method: Option<String>,
    /// Headers to add, as `(name, value)`; `content-type` replaces the JSON one.
    pub headers: Vec<(String, String)>,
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
        if request
            .method
            .as_deref()
            .is_some_and(|m| !METHODS.contains(&m))
        {
            return Err(format!("the method is one of {}", METHODS.join(", ")));
        }
        if request.headers.len() > MAX_HEADERS {
            return Err(format!("at most {MAX_HEADERS} headers"));
        }
        if self.pending >= MAX_PENDING {
            return Err("too many requests at once".to_string());
        }
        run(id, request, self.send.clone())?;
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

#[cfg(target_arch = "wasm32")]
use crate::page::run;

/// Makes the request on a thread of its own.
#[cfg(not(target_arch = "wasm32"))]
fn run(id: u64, request: Request, send: Sender<(u64, Reply)>) -> Result<(), String> {
    std::thread::Builder::new()
        .name("orbe-http".to_string())
        .spawn(move || {
            // Nobody waits for it once the game is over.
            let _ = send.send((id, fetch(&request)));
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

impl Request {
    /// How long it may take.
    pub(crate) fn patience(&self) -> Duration {
        Duration::try_from_secs_f64(self.timeout)
            .ok()
            .filter(|t| !t.is_zero())
            .unwrap_or(TIMEOUT)
    }

    /// The method it uses.
    pub(crate) fn verb(&self) -> &str {
        self.method.as_deref().unwrap_or(match self.body {
            Some(_) => "POST",
            None => "GET",
        })
    }

    /// Whether it has something to send and does not say what it is, which is then JSON.
    pub(crate) fn is_plain_json(&self) -> bool {
        let typed = |(name, _): &(String, String)| name.eq_ignore_ascii_case("content-type");
        self.body.is_some() && !self.headers.iter().any(typed)
    }

    /// Most bytes of its reply.
    pub(crate) fn most(&self) -> u64 {
        match self.limit {
            0 => MAX_BODY,
            n => n.min(MAX_BODY),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn fetch(request: &Request) -> Reply {
    ask(request).unwrap_or_else(|why| Reply {
        ok: false,
        code: 0,
        body: why.to_string(),
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn ask(request: &Request) -> Result<Reply, ureq::Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(request.patience()))
        .max_redirects(request.redirects)
        // A 404 is an answer the game may want to read.
        .http_status_as_error(false)
        .build()
        .into();
    let mut asked = ureq::http::Request::builder()
        .method(request.verb())
        .uri(&request.url);
    if request.is_plain_json() {
        asked = asked.header("content-type", "application/json");
    }
    // A name or value with a line break in it is refused here.
    for (name, value) in &request.headers {
        asked = asked.header(name, value);
    }
    let mut response = match &request.body {
        Some(body) => agent.run(asked.body(body.as_str())?)?,
        None => agent.run(asked.body(())?)?,
    };
    let bytes = response
        .body_mut()
        .with_config()
        .limit(request.most())
        .read_to_vec()?;
    Ok(Reply {
        ok: true,
        code: response.status().as_u16(),
        body: String::from_utf8_lossy(&bytes).into_owned(),
    })
}

/// Check the decoded chunk before copying it into the reply.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn fits(used: usize, chunk: u32, limit: u64) -> bool {
    limit
        .checked_sub(used as u64)
        .is_some_and(|room| u64::from(chunk) <= room)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn decoded_chunks_must_fit_the_remaining_space() {
        assert!(fits(5, 3, 8));
        assert!(fits(8, 0, 8));
        assert!(!fits(8, 1, 8));
        assert!(!fits(0, u32::MAX, MAX_BODY));
        assert!(!fits(9, 0, 8));
    }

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
            method: None,
            headers: Vec::new(),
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
    fn a_method_and_headers_go_as_asked() {
        let (url, asked) = server("HTTP/1.1 204 No\r\ncontent-length: 0\r\n\r\n");
        let mut requests = Requests::default();
        let drop = Request {
            method: Some("DELETE".into()),
            headers: vec![("x-key".into(), "abc".into())],
            ..request(&url, None)
        };
        requests.start(1, drop.clone()).unwrap();
        assert_eq!(wait(&mut requests).1.code, 204);
        let asked = asked.join().unwrap();
        assert!(asked.starts_with("DELETE /score") && asked.contains("x-key: abc"));
        let odd = Request {
            method: Some("TRACE".into()),
            ..drop.clone()
        };
        assert!(requests.start(2, odd).is_err());
        let split = Request {
            headers: vec![("x-key".into(), "a\r\nb: c".into())],
            ..drop
        };
        requests.start(3, split).unwrap();
        assert!(!wait(&mut requests).1.ok);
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
