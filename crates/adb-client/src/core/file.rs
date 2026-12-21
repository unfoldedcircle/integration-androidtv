//! Writing a small file to the TV through its shell (design D8 of the change adb-protocol),
//! without I/O and without a clock.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! One stream with `shell_v2` runs
//!
//! ```text
//! cat > '<path>.tmp' && [ $(wc -c < '<path>.tmp') -eq <size> ] && chmod <mode> '<path>.tmp' && mv '<path>.tmp' '<path>' || { rm -f '<path>.tmp'; exit 1; }
//! ```
//!
//! The content goes to its standard input as it is, then standard input is closed. Exit code 0
//! is the confirmation. The size check keeps a part of the content from being moved into place
//! when the connection breaks, and `mv` replaces an earlier file only with a complete one.

use std::fmt;
use std::time::{Duration, Instant};

use super::command::Reader;
use super::shell::quote;
use crate::Error;

/// The largest file: 1 MiB.
pub const FILE_MAX: usize = 1024 * 1024;

/// How long writing a file may take, from the request to the TV's confirmation: 30 s. When it
/// passes, the stream is closed and the result is [`Error::NoAnswer`]; the file is the earlier
/// one or none.
pub const FILE_TIME: Duration = Duration::from_secs(30);

/// The largest permission bits: `0o7777`.
pub const MODE_MAX: u32 = 0o7777;

/// Checks a path: letters, digits, `.`, `_`, `-` and `/` only, not empty, not starting with `-`
/// (an option for `chmod` and `mv`), not ending with `/`.
///
/// # Errors
///
/// [`Error::InvalidRequest`] for a path that is not allowed.
pub fn check_path(path: &str) -> Result<(), Error> {
    let allowed = path
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/'));
    if path.is_empty() || !allowed || path.starts_with('-') || path.ends_with('/') {
        return Err(Error::InvalidRequest(
            "a path other than letters, digits, '.', '_', '-' and '/'",
        ));
    }
    Ok(())
}

/// The command line that writes `size` bytes of standard input to `path` with `mode`.
///
/// The path is quoted, though the rule of [`check_path`] leaves nothing to quote. The size is
/// compared without quotes, so the spaces some `wc` put before the number do not matter.
#[must_use]
pub fn command_line(path: &str, mode: u32, size: usize) -> String {
    let tmp = quote(&format!("{path}.tmp"));
    let path = quote(path);
    format!(
        "cat > {tmp} && [ $(wc -c < {tmp}) -eq {size} ] && chmod {mode:o} {tmp} && \
         mv {tmp} {path} || {{ rm -f {tmp}; exit 1; }}"
    )
}

/// Checks a request to write a file, before anything is sent.
pub(super) fn check(path: &str, mode: u32, size: usize) -> Result<(), Error> {
    check_path(path)?;
    if mode > MODE_MAX {
        return Err(Error::InvalidRequest("permission bits over 0o7777"));
    }
    if size > FILE_MAX {
        return Err(Error::InvalidRequest("a file over 1 MiB"));
    }
    Ok(())
}

/// A file being written.
pub(super) struct FileWrite {
    /// The content as standard input packets with the close of standard input; taken when the
    /// stream is open.
    pub(super) input: Option<bytes::Bytes>,
    pub(super) reader: Reader,
    /// The bytes of output and error text of the command: counted for the log, not kept.
    pub(super) output: usize,
    pub(super) deadline: Instant,
    pub(super) started: Instant,
    pub(super) size: usize,
}

/// Never prints the content, only its length (design D11).
impl fmt::Debug for FileWrite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileWrite")
            .field("size", &self.size)
            .field("input_len", &self.input.as_ref().map(bytes::Bytes::len))
            .field("output", &self.output)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_is_that_of_the_design() {
        assert_eq!(
            command_line("/data/local/tmp/helper.dex", 0o644, 6000),
            "cat > '/data/local/tmp/helper.dex.tmp' && \
             [ $(wc -c < '/data/local/tmp/helper.dex.tmp') -eq 6000 ] && \
             chmod 644 '/data/local/tmp/helper.dex.tmp' && \
             mv '/data/local/tmp/helper.dex.tmp' '/data/local/tmp/helper.dex' || \
             { rm -f '/data/local/tmp/helper.dex.tmp'; exit 1; }"
        );
        assert!(command_line("x", 0o4755, 0).contains("chmod 4755 'x.tmp'"));
    }

    #[test]
    fn a_path_holds_letters_digits_dot_underscore_dash_and_slash_only() {
        for path in [
            "/data/local/tmp/helper.dex",
            "relative/file_1-2.txt",
            "/a",
            "x",
        ] {
            assert_eq!(check_path(path), Ok(()), "{path}");
        }
        for path in [
            "",
            "/tmp/a b",
            "/tmp/it's",
            "/tmp/$(id)",
            "/tmp/a;b",
            "/tmp/a\nb",
            "/tmp/ü",
            "-rf",
            "/tmp/",
            "/tmp/a*",
        ] {
            assert!(
                matches!(check_path(path), Err(Error::InvalidRequest(_))),
                "{path:?}"
            );
        }
    }

    #[test]
    fn a_request_is_checked_before_anything_is_sent() {
        assert_eq!(check("/tmp/x", 0o755, FILE_MAX), Ok(()));
        assert_eq!(check("/tmp/x", 0o7777, 0), Ok(()));
        assert_eq!(
            check("/tmp/x", 0o644, FILE_MAX + 1),
            Err(Error::InvalidRequest("a file over 1 MiB"))
        );
        assert_eq!(
            check("/tmp/x", 0o10000, 1),
            Err(Error::InvalidRequest("permission bits over 0o7777"))
        );
        assert!(check("/tmp/a b", 0o644, 1).is_err());
        assert_eq!(FILE_MAX, 1024 * 1024);
    }

    #[test]
    fn the_debug_output_shows_no_content() {
        let now = Instant::now();
        let file = FileWrite {
            input: Some(bytes::Bytes::from_static(b"private-content-here")),
            reader: Reader::new(true),
            output: 0,
            deadline: now + FILE_TIME,
            started: now,
            size: 15,
        };
        let text = format!("{file:?}");
        assert!(!text.contains("private"), "{text}");
        // 112 is the first byte of the content, as a debug print of bytes would show it.
        assert!(!text.contains("112"), "{text}");
        assert!(text.contains("input_len: Some(20)"), "{text}");
    }
}
