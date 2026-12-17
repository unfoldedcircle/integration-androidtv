//! Helpers of the unit tests: a directory of their own, and the log they write.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// A directory of its own for a test under the system's temporary directory, removed at the
/// end.
pub(crate) struct TestDir(PathBuf);

impl TestDir {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "intg-androidtv-unit-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a test directory");
        Self(dir)
    }

    /// A copy of the fixture `name` of the Python driver's configuration directories.
    pub(crate) fn fixture(name: &str) -> Self {
        let dir = Self::new();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/python")
            .join(name);
        for entry in fs::read_dir(fixture).expect("the fixture") {
            let entry = entry.expect("an entry");
            fs::copy(entry.path(), dir.0.join(entry.file_name())).expect("copied");
        }
        dir
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// Writes a file into the directory.
    pub(crate) fn write(&self, name: &str, content: impl AsRef<[u8]>) {
        fs::write(self.0.join(name), content).expect("a test file");
    }

    /// The names of the files in the directory, sorted.
    pub(crate) fn files(&self) -> Vec<String> {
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
        // A test may leave the directory read-only.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The log of `run`: one line per event, with its fields.
pub(crate) fn capture_log<R>(run: impl FnOnce() -> R) -> (R, String) {
    let log = Arc::new(Mutex::new(String::new()));
    let result = tracing::subscriber::with_default(Capture(log.clone()), run);
    let text = log.lock().unwrap_or_else(PoisonError::into_inner).clone();
    (result, text)
}

/// Captures the log of the current thread until the guard is dropped, for an asynchronous
/// test on a runtime with one thread. Read it with [`CapturedLog::text`].
pub(crate) fn capture_async_log() -> CapturedLog {
    let log = Arc::new(Mutex::new(String::new()));
    let guard = tracing::subscriber::set_default(Capture(log.clone()));
    CapturedLog { log, _guard: guard }
}

/// The log captured by [`capture_async_log`].
pub(crate) struct CapturedLog {
    log: Arc<Mutex<String>>,
    _guard: tracing::subscriber::DefaultGuard,
}

impl CapturedLog {
    pub(crate) fn text(&self) -> String {
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// A subscriber that writes each event as a line of `name=value` pairs.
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
