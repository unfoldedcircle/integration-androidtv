//! The banner server of the simulated SHIELD (task 7.2 of the change shield-apps): a plain HTTP
//! server on a port of its own that serves the banner image of each app by its package, and stops
//! a while after the last request, as the SHIELD's does (design D6 of the change
//! shield-protocol). The images are PNG images of one colour, made here.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;

/// How long a SHIELD's banner server runs after the last request (design D6 of the change
/// shield-protocol).
pub const BANNER_IDLE: Duration = Duration::from_secs(20);

/// The size of a banner image.
pub const BANNER_WIDTH: u32 = 320;
/// The height of a banner image.
pub const BANNER_HEIGHT: u32 = 180;

/// The longest request the server reads.
const MAX_REQUEST: usize = 8 * 1024;

/// The banner of an app, as the test chose it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Banner {
    /// A PNG image of [`BANNER_WIDTH`] × [`BANNER_HEIGHT`] in a colour of its own for each
    /// number: another number is another image.
    Image(u8),
    /// A PNG image of 1400 × 1300 pixels without compression: over 5 MiB, under 8 MiB.
    TooLarge,
    /// The server answers 404.
    Missing,
    /// The banner address names another host than the SHIELD; nothing serves it.
    OtherHost,
}

impl Default for Banner {
    fn default() -> Self {
        Self::Image(0)
    }
}

impl Banner {
    /// The bytes the server sends; `None` for a 404.
    #[must_use]
    pub fn body(self) -> Option<Vec<u8>> {
        match self {
            Self::Image(number) => Some(png(
                BANNER_WIDTH,
                BANNER_HEIGHT,
                [number.wrapping_mul(53), 128, 255 - number],
            )),
            Self::TooLarge => Some(png(1400, 1300, [200, 30, 30])),
            Self::Missing | Self::OtherHost => None,
        }
    }
}

/// What the server answers for a path without its `/`: the body, or `None` for a 404. It is
/// called once per request, so it can also record the request.
pub type Answer = Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

/// Starts a banner server on a free port of `127.0.0.1` and returns the port. It stops `idle`
/// after its start or its last request.
///
/// # Panics
///
/// If no loopback port can be bound, or outside a Tokio runtime.
#[must_use]
pub fn start(idle: Duration, answer: Answer) -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("address").port();
    listener.set_nonblocking(true).expect("non-blocking");
    let listener = TcpListener::from_std(listener).expect("a Tokio listener");
    tokio::spawn(serve(listener, idle, answer));
    port
}

async fn serve(listener: TcpListener, idle: Duration, answer: Answer) {
    let mut until = Instant::now() + idle;
    loop {
        let accepted = tokio::select! {
            accepted = listener.accept() => accepted,
            () = tokio::time::sleep_until(until) => return,
        };
        let Ok((tcp, _)) = accepted else {
            continue;
        };
        until = Instant::now() + idle;
        tokio::spawn(respond(tcp, answer.clone()));
    }
}

async fn respond(mut tcp: TcpStream, answer: Answer) {
    let mut request = Vec::new();
    let mut buffer = [0; 1024];
    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
        match tcp.read(&mut buffer).await {
            Ok(0) | Err(_) => return,
            Ok(read) => request.extend_from_slice(&buffer[..read]),
        }
        if request.len() > MAX_REQUEST {
            return;
        }
    }
    let text = String::from_utf8_lossy(&request);
    let path = text
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("GET "))
        .and_then(|rest| rest.split(' ').next())
        .and_then(|target| target.strip_prefix('/'))
        .unwrap_or_default()
        .to_owned();
    let response = match answer(&path) {
        Some(body) => {
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            [head.into_bytes(), body].concat()
        }
        None => {
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
        }
    };
    let _ = tcp.write_all(&response).await;
    let _ = tcp.shutdown().await;
}

/// A PNG image of `width` × `height` pixels in one RGB colour, with the image data stored
/// without compression.
#[must_use]
pub fn png(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
    let row: Vec<u8> = std::iter::once(0)
        .chain((0..width).flat_map(|_| rgb))
        .collect();
    let raw: Vec<u8> = (0..height).flat_map(|_| row.iter().copied()).collect();
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    // 8 bits per sample, RGB, deflate, no filter method but the standard, no interlace.
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &zlib_stored(&raw));
    chunk(&mut png, b"IEND", &[]);
    png
}

fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    let length = u32::try_from(data.len()).expect("a chunk under 4 GiB");
    png.extend_from_slice(&length.to_be_bytes());
    let start = png.len();
    png.extend_from_slice(kind);
    png.extend_from_slice(data);
    let crc = crc32(&png[start..]);
    png.extend_from_slice(&crc.to_be_bytes());
}

/// A zlib stream of `data` in stored deflate blocks.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = data.chunks(usize::from(u16::MAX)).collect();
    if blocks.is_empty() {
        out.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    for (index, block) in blocks.iter().enumerate() {
        let last = u8::from(index + 1 == blocks.len());
        let length = u16::try_from(block.len()).expect("at most 65535 bytes");
        out.push(last);
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(&(!length).to_le_bytes());
        out.extend_from_slice(block);
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1_u32, 0_u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    async fn get(port: u16, path: &str) -> std::io::Result<Vec<u8>> {
        let mut tcp = TcpStream::connect(("127.0.0.1", port)).await?;
        let request = format!("GET /{path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
        tcp.write_all(request.as_bytes()).await?;
        let mut response = Vec::new();
        tcp.read_to_end(&mut response).await?;
        Ok(response)
    }

    fn body(response: &[u8]) -> &[u8] {
        let end = response
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("a head");
        &response[end + 4..]
    }

    #[test]
    fn the_checksums_are_those_of_the_standards() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    }

    #[test]
    fn a_png_has_its_chunks_and_its_size() {
        let image = png(2, 1, [1, 2, 3]);
        assert!(image.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(&image[12..16], b"IHDR");
        assert_eq!(&image[16..24], &[0, 0, 0, 2, 0, 0, 0, 1]);
        assert!(image.ends_with(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82]));
        // Two images of other colours differ.
        assert_ne!(Banner::Image(1).body(), Banner::Image(2).body());
        let large = Banner::TooLarge.body().expect("a body").len();
        assert!(
            large > 5 * 1024 * 1024 && large < 8 * 1024 * 1024,
            "{large}"
        );
    }

    #[tokio::test]
    async fn it_serves_by_path_records_and_stops_after_the_idle_time() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let answer: Answer = {
            let asked = asked.clone();
            Arc::new(move |path: &str| {
                asked.lock().expect("lock").push(path.to_owned());
                (path == "org.xbmc.kodi").then(|| Banner::Image(3).body().expect("an image"))
            })
        };
        let port = start(Duration::from_millis(300), answer);
        let found = get(port, "org.xbmc.kodi").await.expect("an answer");
        assert!(found.starts_with(b"HTTP/1.1 200 OK\r\n"));
        assert_eq!(body(&found), Banner::Image(3).body().expect("an image"));
        let missing = get(port, "com.example").await.expect("an answer");
        assert!(missing.starts_with(b"HTTP/1.1 404 "));
        assert_eq!(
            *asked.lock().expect("lock"),
            ["org.xbmc.kodi", "com.example"]
        );

        tokio::time::sleep(Duration::from_millis(600)).await;
        assert!(get(port, "org.xbmc.kodi").await.is_err(), "stopped");
    }
}
