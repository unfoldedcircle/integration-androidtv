//! The queries of the TV's shell: the command texts and the parsers of their output, without I/O
//! (design D2 to D6 of the change adb-helper).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! Each [`Query`] is one fixed command that only reads; nothing of a caller or a user is put into
//! it. Its parser takes the output as text ([`decode`]) and returns the value, or `None` when the
//! output holds no line it knows: another print form, or a TV without the service.
//!
//! What all parsers share (design D2):
//!
//! - Line ends are `\n` or `\r\n`, as a terminal of a TV without `shell_v2` writes them, and
//!   lines are indented differently on the same TV, so they are trimmed.
//! - A line that is not known is skipped. A value that cannot be read is unknown. No input makes
//!   a parser fail or panic.
//! - What is kept is bounded: the number of entries, [`TEXT_MAX`] characters of a text and
//!   [`IDENTIFIER_MAX`] bytes of an identifier. A longer text is cut, an entry with a longer
//!   identifier or beyond the number is dropped, and the result says `truncated`.

use std::borrow::Cow;
use std::time::Duration;

use super::command::{CommandLimits, DEFAULT_COMMAND_TIME, DEFAULT_OUTPUT_LIMIT};
use super::model::{Component, IDENTIFIER_MAX, TEXT_MAX};

pub mod foreground;
pub mod media;

/// The time of each query: 10 s, the crate's default for a short command.
pub const QUERY_TIME: Duration = DEFAULT_COMMAND_TIME;

/// The most output of the query `foreground`: 16 KiB.
pub const FOREGROUND_OUTPUT_LIMIT: usize = 16 * 1024;

/// The most output of each other query: 256 KiB. The largest seen is 19 KiB.
pub const QUERY_OUTPUT_LIMIT: usize = DEFAULT_OUTPUT_LIMIT;

/// A fixed command of the TV's shell that reads one thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Query {
    /// Its name, for the log and for a person.
    pub name: &'static str,
    /// The command, as it is given to the TV's shell.
    pub command: &'static str,
    /// The most bytes of output. Output that reaches it fails the query.
    pub output: usize,
}

impl Query {
    /// The limits of its command.
    #[must_use]
    pub fn limits(&self) -> CommandLimits {
        CommandLimits {
            output: self.output,
            time: QUERY_TIME,
        }
    }
}

/// The output of a command as text. A byte that is not UTF-8 becomes the replacement character.
#[must_use]
pub fn decode(output: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(output)
}

/// A text of the TV within its bound; `None` for an empty one and for the word `null`, which
/// Android prints for "none". A control character becomes a space, so a text is one line and
/// cannot steer a terminal it is printed on. Sets `truncated` when it is cut.
fn text(raw: &str, truncated: &mut bool) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw == "null" {
        return None;
    }
    let mut chars = raw.chars();
    let kept = chars
        .by_ref()
        .take(TEXT_MAX)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    *truncated |= chars.next().is_some();
    Some(kept)
}

/// An identifier of the TV; `None` for an empty one, and for one over its bound, which sets
/// `truncated`: its entry is dropped.
fn identifier(raw: &str, truncated: &mut bool) -> Option<String> {
    if raw.len() > IDENTIFIER_MAX {
        *truncated = true;
        return None;
    }
    (!raw.is_empty()).then(|| raw.to_owned())
}

/// An activity in the form `<package>/<activity>`; `None` for another form, and for one with a
/// name over its bound, which sets `truncated`.
fn component(raw: &str, truncated: &mut bool) -> Option<Component> {
    let component = Component::parse(raw);
    // A component that is refused for its length is longer than one identifier in any case.
    *truncated |= component.is_none() && raw.contains('/') && raw.len() > IDENTIFIER_MAX;
    component
}

/// The fixtures of the parsers' tests; `tests/data/query/README.md` names the device and the
/// state each comes from.
#[cfg(test)]
macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/query/",
            $name,
            ".txt"
        ))
    };
}
#[cfg(test)]
use fixture;
