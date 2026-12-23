//! Helpers of the store's tests: a directory of their own, the fixtures of the Python driver,
//! and the log a test writes.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

// Each test file uses a part of the helpers.
#![allow(dead_code)]

pub mod adb;
pub mod adb_commands;
pub mod adb_keeper;
pub mod adb_media;
pub mod devices;
pub mod http;
pub mod setup;
pub mod shield;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// A PNG image of 1 × 1 pixel in this colour: images that differ, and that the SDK's artwork takes
/// as they are.
pub fn png(colour: [u8; 3]) -> Vec<u8> {
    png_of(colour, 0)
}

/// The same image with a comment of `comment` bytes, which makes its file that much larger.
pub fn png_of(colour: [u8; 3], comment: usize) -> Vec<u8> {
    fn crc(bytes: &[u8]) -> u32 {
        let mut crc = u32::MAX;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
            }
        }
        !crc
    }
    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut named = kind.to_vec();
        named.extend_from_slice(data);
        let mut chunk = u32::try_from(data.len())
            .expect("short")
            .to_be_bytes()
            .to_vec();
        chunk.extend_from_slice(&named);
        chunk.extend_from_slice(&crc(&named).to_be_bytes());
        chunk
    }
    // One row: no filter, and the pixel.
    let row = [0, colour[0], colour[1], colour[2]];
    let (mut a, mut b) = (1u32, 0u32);
    for byte in row {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    // A zlib stream with one stored block.
    let mut data = vec![0x78, 0x01, 0x01, 0x04, 0x00, 0xFB, 0xFF];
    data.extend_from_slice(&row);
    data.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    // 1 × 1, 8 bits, RGB.
    png.extend(chunk(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0]));
    if comment > 0 {
        let mut text = b"Comment\0".to_vec();
        text.resize(text.len() + comment, b'x');
        png.extend(chunk(b"tEXt", &text));
    }
    png.extend(chunk(b"IDAT", &data));
    png.extend(chunk(b"IEND", &[]));
    png
}

/// A directory of its own for a test under the system's temporary directory, removed at the
/// end.
pub struct TestDir(PathBuf);

impl TestDir {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "intg-androidtv-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a test directory");
        Self(dir)
    }

    /// A copy of the fixture `name`: a configuration directory of the Python driver.
    pub fn fixture(name: &str) -> Self {
        let dir = Self::new();
        for entry in fs::read_dir(fixture_dir(name)).expect("the fixture") {
            let entry = entry.expect("an entry");
            fs::copy(entry.path(), dir.0.join(entry.file_name())).expect("copied");
        }
        dir
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn write(&self, name: &str, content: impl AsRef<[u8]>) {
        fs::write(self.0.join(name), content).expect("a test file");
    }

    pub fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).expect("a file")
    }

    /// Every file of the directory with its content.
    pub fn snapshot(&self) -> BTreeMap<String, Vec<u8>> {
        fs::read_dir(&self.0)
            .expect("the test directory")
            .map(|entry| {
                let entry = entry.expect("an entry");
                let name = entry.file_name().to_string_lossy().into_owned();
                (name, fs::read(entry.path()).expect("a file"))
            })
            .collect()
    }

    /// The names of the files, sorted. Their content is not read: the driver may be deleting
    /// one meanwhile.
    pub fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.0)
            .expect("the test directory")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        names
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The directory of the fixture `name`.
pub fn fixture_dir(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/python")
        .join(name)
}

/// The text of a file of the fixture `name`.
pub fn fixture_text(name: &str, file: &str) -> String {
    fs::read_to_string(fixture_dir(name).join(file)).expect("a fixture file")
}

/// Captures the log of the current thread until it is dropped, for a test on a runtime with
/// one thread.
pub struct CapturedLog {
    log: Arc<Mutex<String>>,
    _guard: tracing::subscriber::DefaultGuard,
}

impl CapturedLog {
    pub fn start() -> Self {
        let log = Arc::new(Mutex::new(String::new()));
        let guard = tracing::subscriber::set_default(Capture(log.clone()));
        Self { log, _guard: guard }
    }

    /// One line per event: its level and its fields as `name=value`.
    pub fn text(&self) -> String {
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

struct Capture(Arc<Mutex<String>>);

impl tracing::Subscriber for Capture {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let mut line = format!("{} ", event.metadata().level());
        event.record(&mut Fields(&mut line));
        line.push('\n');
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_str(&line);
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

struct Fields<'a>(&'a mut String);

impl tracing::field::Visit for Fields<'_> {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        use std::fmt::Write;
        let _ = write!(self.0, "{}={value:?} ", field.name());
    }
}

/// Waits until `done` holds, at most five seconds: for what the driver does in the background.
pub async fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..500 {
        if done() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("not within five seconds: {what}");
}
