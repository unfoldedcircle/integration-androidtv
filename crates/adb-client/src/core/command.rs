//! Commands on the TV's shell (design D7 of the change adb-protocol): the short command whose
//! output the core collects, and the long-running command whose output goes to the caller as it
//! arrives. Without I/O and without a clock.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! | TV | Destination | Output | Exit code | Standard input |
//! |---|---|---|---|---|
//! | with `shell_v2` | `shell,v2,raw:<command>` | output and error text apart | yes | written and closed |
//! | without | `shell:<command>` | combined, through a terminal of the TV | no | written, never closed |
//!
//! The command is sent as the caller wrote it; [`quote`](super::shell::quote) quotes one
//! argument. With its destination it has to fit into one body of the connection, or it is
//! refused locally ([`Error::BodyTooLong`]).

use std::fmt;
use std::time::{Duration, Instant};

use bytes::Bytes;

use super::shell::{Channel, PACKET_HEADER_LEN, PacketDecoder, PacketError, Piece, stdin_packets};
use crate::Error;

/// The feature of a TV that separates output and error text and tells the exit code.
pub const SHELL_V2: &str = "shell_v2";

/// The default limit of a short command's output and error text together: 256 KiB.
pub const DEFAULT_OUTPUT_LIMIT: usize = 256 * 1024;

/// The largest limit of a short command's output and error text a caller may give: 4 MiB.
pub const MAX_OUTPUT_LIMIT: usize = 4 * 1024 * 1024;

/// The default time of a short command: 10 s.
pub const DEFAULT_COMMAND_TIME: Duration = Duration::from_secs(10);

/// The longest time of a short command a caller may give: 1 h. A command that runs longer is a
/// long-running one.
pub const MAX_COMMAND_TIME: Duration = Duration::from_secs(60 * 60);

/// The destination of a command on a TV with or without `shell_v2`.
#[must_use]
pub fn destination(command: &str, separated: bool) -> String {
    if separated {
        format!("shell,v2,raw:{command}")
    } else {
        format!("shell:{command}")
    }
}

/// The limits of a short command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandLimits {
    /// The most bytes of output and error text together that are kept. More ends the command:
    /// its stream is closed and the output is [cut](CommandOutput::cut). At most
    /// [`MAX_OUTPUT_LIMIT`].
    pub output: usize,
    /// How long the command may take, from the request to its end. When it passes, the stream
    /// is closed and the result is [`Error::NoAnswer`]. At most [`MAX_COMMAND_TIME`].
    pub time: Duration,
}

impl Default for CommandLimits {
    /// 256 KiB and 10 s.
    fn default() -> Self {
        Self {
            output: DEFAULT_OUTPUT_LIMIT,
            time: DEFAULT_COMMAND_TIME,
        }
    }
}

/// What a short command wrote, and how it ended.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct CommandOutput {
    /// What the command wrote to standard output; on a TV without `shell_v2` the combined
    /// output and error text, with line ends as the TV's terminal writes them.
    pub stdout: Vec<u8>,
    /// What the command wrote to standard error; always empty on a TV without `shell_v2`.
    pub stderr: Vec<u8>,
    /// The exit code. `None` on a TV without `shell_v2`, when the output was cut, or when the
    /// TV closed the stream without telling it.
    pub exit_code: Option<u8>,
    /// Whether the output reached the caller's limit and the command was ended: the output is
    /// complete up to the limit.
    pub cut: bool,
    /// Whether the TV has `shell_v2`: output and error text apart, and an exit code. If not, the
    /// output is combined and there is no exit code.
    pub separated: bool,
}

/// Never prints the output (design D11).
impl fmt::Debug for CommandOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandOutput")
            .field("stdout", &format_args!("{} bytes", self.stdout.len()))
            .field("stderr", &format_args!("{} bytes", self.stderr.len()))
            .field("exit_code", &self.exit_code)
            .field("cut", &self.cut)
            .field("separated", &self.separated)
            .finish()
    }
}

/// How the TV's bytes of a command stream are read: as packets, or as one combined output.
#[derive(Debug)]
pub(super) enum Reader {
    /// `shell_v2`.
    Packets(PacketDecoder),
    /// Without `shell_v2`.
    Raw,
}

impl Reader {
    pub(super) fn new(separated: bool) -> Self {
        if separated {
            Self::Packets(PacketDecoder::new())
        } else {
            Self::Raw
        }
    }

    pub(super) fn separated(&self) -> bool {
        matches!(self, Self::Packets(_))
    }

    /// The pieces of one body of the TV.
    pub(super) fn read(&mut self, data: Bytes) -> Result<Vec<Piece>, PacketError> {
        match self {
            Self::Packets(decoder) => {
                let mut pieces = Vec::new();
                decoder.push(data, &mut pieces)?;
                Ok(pieces)
            }
            Self::Raw => Ok(vec![Piece::Output(Channel::Stdout, data)]),
        }
    }

    /// Standard input as the TV takes it: packets with `shell_v2`, as it is without.
    pub(super) fn stdin(&self, data: &[u8], max_body: usize) -> Bytes {
        match self {
            Self::Packets(_) => stdin_packets(data, max_body - PACKET_HEADER_LEN, false),
            Self::Raw => Bytes::copy_from_slice(data),
        }
    }
}

/// What a short command does after a body of the TV.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Progress {
    /// Wants more.
    Running,
    /// Ended with an exit code, or its output reached the limit: the result is ready.
    Done,
}

/// A short command whose output the core collects (design D7).
#[derive(Debug)]
pub(super) struct Collect {
    pub(super) reader: Reader,
    pub(super) output: CommandOutput,
    pub(super) limit: usize,
    /// When the command ends as "no answer".
    pub(super) deadline: Instant,
    pub(super) time: Duration,
    pub(super) started: Instant,
}

impl Collect {
    /// `limits` passed [`check_limits`]: its time is at most [`MAX_COMMAND_TIME`], so the
    /// deadline can be calculated.
    pub(super) fn new(separated: bool, limits: CommandLimits, now: Instant) -> Self {
        Self {
            reader: Reader::new(separated),
            output: CommandOutput {
                separated,
                ..CommandOutput::default()
            },
            limit: limits.output,
            deadline: now + limits.time,
            time: limits.time,
            started: now,
        }
    }

    /// Takes the pieces of one body.
    pub(super) fn take(&mut self, pieces: Vec<Piece>) -> Progress {
        for piece in pieces {
            match piece {
                Piece::Output(channel, data) => {
                    let kept = self.output.stdout.len() + self.output.stderr.len();
                    let room = self.limit - kept;
                    let target = match channel {
                        Channel::Stdout => &mut self.output.stdout,
                        Channel::Stderr => &mut self.output.stderr,
                    };
                    if data.len() > room {
                        target.extend_from_slice(&data[..room]);
                        self.output.cut = true;
                        return Progress::Done;
                    }
                    target.extend_from_slice(&data);
                }
                Piece::Exit(code) => {
                    self.output.exit_code = Some(code);
                    return Progress::Done;
                }
            }
        }
        Progress::Running
    }
}

/// A long-running command whose output goes to the caller (design D7).
#[derive(Debug)]
pub(super) struct Running {
    pub(super) reader: Reader,
    pub(super) started: Instant,
}

/// Checks the limits a caller gave: the output at most [`MAX_OUTPUT_LIMIT`], the time at most
/// [`MAX_COMMAND_TIME`]. A time without a bound, added to the current time, would be a time
/// that cannot be.
pub(super) fn check_limits(limits: &CommandLimits) -> Result<(), Error> {
    if limits.output > MAX_OUTPUT_LIMIT {
        return Err(Error::InvalidRequest("an output limit over 4 MiB"));
    }
    if limits.time > MAX_COMMAND_TIME {
        return Err(Error::InvalidRequest("a command time over 1 h"));
    }
    Ok(())
}

/// Checks the command a caller gave: not empty. A TV starts an interactive shell for a
/// destination without a command, which never ends.
pub(super) fn check_command(command: &str) -> Result<(), Error> {
    if command.trim().is_empty() {
        return Err(Error::InvalidRequest("an empty command"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stdout(data: &'static [u8]) -> Piece {
        Piece::Output(Channel::Stdout, Bytes::from_static(data))
    }

    fn stderr(data: &'static [u8]) -> Piece {
        Piece::Output(Channel::Stderr, Bytes::from_static(data))
    }

    #[test]
    fn the_destination_names_the_protocol() {
        assert_eq!(destination("echo hi", true), "shell,v2,raw:echo hi");
        assert_eq!(destination("echo hi", false), "shell:echo hi");
    }

    #[test]
    fn the_default_limits_are_those_of_the_design() {
        let limits = CommandLimits::default();
        assert_eq!(limits.output, 256 * 1024);
        assert_eq!(limits.time, Duration::from_secs(10));
        assert_eq!(check_limits(&limits), Ok(()));
        let most = CommandLimits {
            output: 4 * 1024 * 1024,
            ..limits
        };
        assert_eq!(check_limits(&most), Ok(()));
        let over = CommandLimits {
            output: most.output + 1,
            ..limits
        };
        assert!(matches!(check_limits(&over), Err(Error::InvalidRequest(_))));
    }

    #[test]
    fn the_time_of_a_command_is_at_most_an_hour() {
        let limits = CommandLimits::default();
        assert_eq!(MAX_COMMAND_TIME, Duration::from_secs(3600));
        let longest = CommandLimits {
            time: MAX_COMMAND_TIME,
            ..limits
        };
        assert_eq!(check_limits(&longest), Ok(()));
        // The deadline of the longest time can be calculated.
        let now = Instant::now();
        let collect = Collect::new(true, longest, now);
        assert_eq!(collect.deadline, now + MAX_COMMAND_TIME);
        for time in [MAX_COMMAND_TIME + Duration::from_nanos(1), Duration::MAX] {
            assert_eq!(
                check_limits(&CommandLimits { time, ..limits }),
                Err(Error::InvalidRequest("a command time over 1 h"))
            );
        }
    }

    #[test]
    fn a_command_is_not_empty() {
        for command in ["", " ", "\t\n ", "\r\n"] {
            assert_eq!(
                check_command(command),
                Err(Error::InvalidRequest("an empty command")),
                "{command:?}"
            );
        }
        for command in ["ls", " ls ", ":"] {
            assert_eq!(check_command(command), Ok(()), "{command:?}");
        }
    }

    #[test]
    fn output_and_error_text_are_collected_apart_until_the_exit() {
        let now = Instant::now();
        let mut collect = Collect::new(true, CommandLimits::default(), now);
        assert_eq!(
            collect.take(vec![stdout(b"a"), stderr(b"oops"), stdout(b"b")]),
            Progress::Running
        );
        assert_eq!(collect.take(vec![Piece::Exit(3)]), Progress::Done);
        assert_eq!(collect.output.stdout, b"ab");
        assert_eq!(collect.output.stderr, b"oops");
        assert_eq!(collect.output.exit_code, Some(3));
        assert!(!collect.output.cut && collect.output.separated);
        assert_eq!(collect.deadline, now + Duration::from_secs(10));
    }

    #[test]
    fn output_over_the_limit_is_cut_at_the_limit() {
        let limits = CommandLimits {
            output: 5,
            ..CommandLimits::default()
        };
        let mut collect = Collect::new(true, limits, Instant::now());
        assert_eq!(collect.take(vec![stdout(b"abc")]), Progress::Running);
        // Output and error text count together; what comes after the cut is not kept.
        assert_eq!(
            collect.take(vec![stderr(b"defg"), Piece::Exit(0)]),
            Progress::Done
        );
        assert_eq!(collect.output.stdout, b"abc");
        assert_eq!(collect.output.stderr, b"de");
        assert_eq!((collect.output.cut, collect.output.exit_code), (true, None));
    }

    #[test]
    fn exactly_the_limit_is_not_cut() {
        let limits = CommandLimits {
            output: 3,
            ..CommandLimits::default()
        };
        let mut collect = Collect::new(true, limits, Instant::now());
        assert_eq!(collect.take(vec![stdout(b"abc")]), Progress::Running);
        assert_eq!(collect.take(vec![Piece::Exit(0)]), Progress::Done);
        assert!(!collect.output.cut);
    }

    #[test]
    fn without_shell_v2_the_output_is_combined() {
        let mut reader = Reader::new(false);
        assert!(!reader.separated());
        let body = Bytes::from_static(b"\x01\x05\x00\x00\x00 is text here");
        assert_eq!(
            reader.read(body.clone()),
            Ok(vec![Piece::Output(Channel::Stdout, body)])
        );
        assert_eq!(&reader.stdin(b"line\n", 4096)[..], b"line\n");
        let reader = Reader::new(true);
        assert_eq!(
            &reader.stdin(b"line\n", 4096)[..],
            b"\x00\x05\x00\x00\x00line\n"
        );
    }

    #[test]
    fn the_debug_output_shows_no_output() {
        let output = CommandOutput {
            stdout: b"private-out".to_vec(),
            stderr: b"private-err".to_vec(),
            exit_code: Some(1),
            cut: false,
            separated: true,
        };
        let text = format!("{output:?}");
        assert!(!text.contains("private"), "{text}");
        assert!(text.contains("11 bytes"), "{text}");
    }
}
