//! The command line that writes a file (design D8 of the change adb-protocol), run by the shell
//! of the build host: what it promises is a property of the shell text, so it is tried with a
//! shell.
//!
//! The promise: the path holds the new content with its permission bits when the command ends
//! with exit code 0, and the earlier file otherwise, with nothing left next to it. A part of the
//! content, as a connection that breaks leaves it, is never moved into place.
//!
//! This is `sh` of the build host with its `cat`, `wc`, `chmod`, `mv` and `rm`. The shell of a
//! TV is mksh with toybox (Android 6 and later) or toolbox: that the same line does the same
//! there is device check 8.5 of the change, not this test.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

#![cfg(unix)]

use std::fs;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use adb_client::core::file::{check_path, command_line};

/// The file, relative to the directory the command runs in: the temporary directory of the host
/// may hold characters the rule of a path does not allow.
const PATH: &str = "tmp/helper.dex";
const EARLIER: &[u8] = b"the earlier file\n";
const EARLIER_MODE: u32 = 0o600;

/// A directory of its own for one test, removed when the test ends.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.subsec_nanos());
        let name = format!(
            "adb-client-file-command-{}-{}-{nanos}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let dir = std::env::temp_dir().join(name);
        fs::create_dir_all(dir.join("tmp")).expect("a directory for the test");
        Self(dir)
    }

    fn file(&self) -> PathBuf {
        self.0.join(PATH)
    }

    /// The names in the directory of the file.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.0.join("tmp"))
            .expect("readable")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .into_string()
                    .expect("text")
            })
            .collect();
        names.sort();
        names
    }

    /// Puts the earlier file in place.
    fn with_the_earlier_file(self) -> Self {
        fs::write(self.file(), EARLIER).expect("written");
        fs::set_permissions(self.file(), fs::Permissions::from_mode(EARLIER_MODE)).expect("set");
        self
    }

    /// Runs the command line for `size` bytes with `input` as its standard input, then the end
    /// of standard input. Returns the exit code.
    fn write(&self, mode: u32, size: usize, input: &[u8]) -> i32 {
        check_path(PATH).expect("a path the rule allows");
        let mut child = Command::new("sh")
            .arg("-c")
            .arg(command_line(PATH, mode, size))
            .current_dir(&self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("the shell of the build host");
        let mut stdin = child.stdin.take().expect("piped");
        stdin.write_all(input).expect("the shell reads its input");
        // The end of standard input, as the close packet gives it to the command on a TV.
        drop(stdin);
        let status = child.wait().expect("the shell ends");
        status.code().expect("an exit code")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn mode_of(path: &Path) -> u32 {
    fs::metadata(path).expect("the file").permissions().mode() & 0o7777
}

/// The earlier file is as it was, and nothing is left next to it.
fn assert_unchanged(dir: &Dir) {
    assert_eq!(fs::read(dir.file()).expect("the earlier file"), EARLIER);
    assert_eq!(mode_of(&dir.file()), EARLIER_MODE);
    assert_eq!(dir.names(), ["helper.dex"], "no temporary file is left");
}

fn content() -> Vec<u8> {
    // Any bytes: zero bytes, line ends and bytes that are no text among them.
    (0..6000u32).map(|i| (i * 7 % 256) as u8).collect()
}

#[test]
fn the_whole_content_replaces_the_earlier_file() {
    let dir = Dir::new().with_the_earlier_file();
    let content = content();
    assert_eq!(dir.write(0o640, content.len(), &content), 0);
    assert_eq!(fs::read(dir.file()).expect("the new file"), content);
    assert_eq!(mode_of(&dir.file()), 0o640);
    assert_eq!(dir.names(), ["helper.dex"], "no temporary file is left");
}

#[test]
fn a_file_is_written_where_none_was() {
    let dir = Dir::new();
    let content = content();
    assert_eq!(dir.write(0o755, content.len(), &content), 0);
    assert_eq!(fs::read(dir.file()).expect("the new file"), content);
    assert_eq!(mode_of(&dir.file()), 0o755);
    assert_eq!(dir.names(), ["helper.dex"]);
}

#[test]
fn a_part_of_the_content_leaves_the_earlier_file() {
    let dir = Dir::new().with_the_earlier_file();
    let content = content();
    // The connection broke after 4096 bytes, and after all but the last one.
    for part in [4096, content.len() - 1] {
        assert_eq!(dir.write(0o640, content.len(), &content[..part]), 1);
        assert_unchanged(&dir);
    }
}

#[test]
fn no_content_leaves_the_earlier_file() {
    let dir = Dir::new().with_the_earlier_file();
    assert_eq!(dir.write(0o640, 6000, b""), 1);
    assert_unchanged(&dir);
}

#[test]
fn more_than_the_content_leaves_the_earlier_file() {
    let dir = Dir::new().with_the_earlier_file();
    let content = content();
    assert_eq!(dir.write(0o640, content.len() - 1, &content), 1);
    assert_unchanged(&dir);
}

#[test]
fn a_part_of_the_content_leaves_no_file_where_none_was() {
    let dir = Dir::new();
    assert_eq!(dir.write(0o640, 6000, b"a part"), 1);
    assert!(dir.names().is_empty(), "{:?}", dir.names());
}

#[test]
fn an_empty_file_is_written() {
    let dir = Dir::new().with_the_earlier_file();
    assert_eq!(dir.write(0o644, 0, b""), 0);
    assert_eq!(fs::read(dir.file()).expect("the new file"), b"");
    assert_eq!(mode_of(&dir.file()), 0o644);
    assert_eq!(dir.names(), ["helper.dex"]);
}
