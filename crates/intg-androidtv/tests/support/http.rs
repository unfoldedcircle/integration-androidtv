//! A fake HTTP server on a local port for the store's pages and the image servers (task 5.1 of
//! the change app-metadata): it records each request with its path, query and headers, and
//! answers by path. No test reaches the internet.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;

/// A PNG of 1 × 1 pixel: an icon or a media image that differs from the Android TV image.
pub const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

/// What the server answers for a path.
#[derive(Debug, Clone)]
pub enum Answer {
    /// 200 with this body and content type, and these further headers.
    Body {
        content_type: &'static str,
        body: Vec<u8>,
        headers: Vec<(&'static str, String)>,
    },
    /// This status without a body.
    Status(u16),
    /// 302 to this location.
    Redirect(String),
    /// The answer after a while.
    Slow(Duration, Box<Answer>),
    /// The answer once the test opened the gate: for a test that must see what happens before.
    Held(Gate, Box<Answer>),
    /// 200 with a body that never ends.
    Endless,
    /// Nothing, ever.
    Hang,
}

impl Answer {
    /// A page of HTML.
    pub fn page(html: impl Into<String>) -> Self {
        Self::Body {
            content_type: "text/html; charset=utf-8",
            body: html.into().into_bytes(),
            headers: Vec::new(),
        }
    }

    /// A PNG image.
    pub fn png(bytes: &[u8]) -> Self {
        Self::Body {
            content_type: "image/png",
            body: bytes.to_vec(),
            headers: Vec::new(),
        }
    }

    /// The same answer with a header more.
    pub fn with_header(self, name: &'static str, value: impl Into<String>) -> Self {
        match self {
            Self::Body {
                content_type,
                body,
                mut headers,
            } => {
                headers.push((name, value.into()));
                Self::Body {
                    content_type,
                    body,
                    headers,
                }
            }
            other => other,
        }
    }
}

/// A gate that holds an answer until the test opens it; it stays open.
#[derive(Debug, Clone)]
pub struct Gate(Arc<watch::Sender<bool>>);

impl Gate {
    pub fn new() -> Self {
        Self(Arc::new(watch::channel(false).0))
    }

    /// Lets every held answer through, now and later.
    pub fn open(&self) {
        self.0.send_replace(true);
    }

    async fn passed(&self) {
        let _ = self.0.subscribe().wait_for(|open| *open).await;
    }
}

/// A request the server received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: Option<String>,
    /// The headers, with their names in lower case.
    pub headers: Vec<(String, String)>,
}

impl Request {
    /// The value of a header.
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_str())
    }

    /// The path with the query.
    pub fn target(&self) -> String {
        match &self.query {
            Some(query) => format!("{}?{query}", self.path),
            None => self.path.clone(),
        }
    }
}

#[derive(Default)]
struct Shared {
    /// The answers by path with query, or by path.
    answers: HashMap<String, Answer>,
    requests: Vec<Request>,
}

/// The fake server; it stops when dropped.
pub struct FakeHttp {
    addr: SocketAddr,
    shared: Arc<Mutex<Shared>>,
    task: JoinHandle<()>,
}

impl FakeHttp {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let addr = listener.local_addr().expect("an address");
        let shared = Arc::new(Mutex::new(Shared::default()));
        let serving = shared.clone();
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serve(stream, serving.clone()));
            }
        });
        Self { addr, shared, task }
    }

    /// `http://127.0.0.1:<port>`.
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Answers `target`, a path with or without a query; a path with its query wins over the
    /// path alone. Any other path is answered 404.
    pub fn answer(&self, target: &str, answer: Answer) {
        self.lock().answers.insert(target.to_owned(), answer);
    }

    /// Every request so far.
    pub fn requests(&self) -> Vec<Request> {
        self.lock().requests.clone()
    }

    /// The requests of `path`.
    pub fn requests_to(&self, path: &str) -> Vec<Request> {
        let requests = self.requests();
        requests.into_iter().filter(|r| r.path == path).collect()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for FakeHttp {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The request head of a connection; `None` if it does not come.
async fn head(stream: &mut TcpStream) -> Option<Request> {
    let mut buffer = Vec::new();
    let mut piece = [0_u8; 1024];
    while !buffer.windows(4).any(|w| w == b"\r\n\r\n") {
        let read = stream.read(&mut piece).await.ok()?;
        if read == 0 || buffer.len() > 64 * 1024 {
            return None;
        }
        buffer.extend_from_slice(&piece[..read]);
    }
    let text = String::from_utf8_lossy(&buffer);
    let mut lines = text.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_owned();
    let target = first.next()?;
    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (path.to_owned(), Some(query.to_owned())),
        None => (target.to_owned(), None),
    };
    let headers = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    Some(Request {
        method,
        path,
        query,
        headers,
    })
}

async fn serve(mut stream: TcpStream, shared: Arc<Mutex<Shared>>) {
    let Some(request) = head(&mut stream).await else {
        return;
    };
    let answer = {
        let mut shared = shared.lock().unwrap_or_else(PoisonError::into_inner);
        let answer = shared
            .answers
            .get(&request.target())
            .or_else(|| shared.answers.get(&request.path))
            .cloned()
            .unwrap_or(Answer::Status(404));
        shared.requests.push(request);
        answer
    };
    respond(&mut stream, answer).await;
}

async fn respond(stream: &mut TcpStream, mut answer: Answer) {
    let answer = loop {
        answer = match answer {
            Answer::Slow(delay, later) => {
                tokio::time::sleep(delay).await;
                *later
            }
            Answer::Held(gate, later) => {
                gate.passed().await;
                *later
            }
            now => break now,
        };
    };
    let head = |status: u16, headers: &str| {
        format!("HTTP/1.1 {status} X\r\nConnection: close\r\n{headers}\r\n").into_bytes()
    };
    let bytes = match answer {
        Answer::Body {
            content_type,
            body,
            headers,
        } => {
            let mut extra = format!(
                "Content-Type: {content_type}\r\nContent-Length: {}\r\n",
                body.len()
            );
            for (name, value) in headers {
                extra.push_str(&format!("{name}: {value}\r\n"));
            }
            let mut bytes = head(200, &extra);
            bytes.extend_from_slice(&body);
            bytes
        }
        Answer::Status(status) => head(status, "Content-Length: 0\r\n"),
        Answer::Redirect(location) => head(
            302,
            &format!("Location: {location}\r\nContent-Length: 0\r\n"),
        ),
        Answer::Endless => {
            if stream
                .write_all(&head(200, "Content-Type: text/html\r\n"))
                .await
                .is_err()
            {
                return;
            }
            let piece = vec![b'x'; 64 * 1024];
            while stream.write_all(&piece).await.is_ok() {}
            return;
        }
        Answer::Hang => {
            std::future::pending::<()>().await;
            return;
        }
        Answer::Slow(..) | Answer::Held(..) => return,
    };
    let _ = stream.write_all(&bytes).await;
    let _ = stream.shutdown().await;
}
