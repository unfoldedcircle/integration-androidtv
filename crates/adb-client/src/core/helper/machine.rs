//! The machine of the helper's client (design D15, D16 of the change adb-helper), without I/O
//! and without a clock.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! One [`Machine`] is one run of the helper program on a TV, from the start of its command to its
//! end. What goes in: the bytes the command wrote ([`Machine::receive`]), and its error text, its
//! exit, a request of the caller or the time ([`Machine::handle`]). What comes out ([`Output`]):
//! lines to write to the command, the greeting, answers, events, and the end with its reason.
//! The layer that owns the command's stream only executes ([`helper`](crate::helper)).
//!
//! # Life of a helper
//!
//! 1. **Greeting.** The first line has to be `- hello` with the crate's protocol version, within
//!    [`GREETING_TIME`]; then [`Output::Ready`]. A process that ends before it, another version or
//!    no greeting in time end the helper as [`Unavailable`].
//! 2. **Running.** A request is checked, numbered and written, and answered when the helper's
//!    `ok` or `error` came. At most [`REQUESTS_MAX`] are open; each has [`ANSWER_TIME`]. What the
//!    helper says by itself comes out as an [`Event`]. After [`PING_AFTER`] without a line written
//!    the machine writes a `ping` of its own, so the helper, which exits after 90 s without a
//!    line, stays, and a helper that hangs is found.
//! 3. **The end**, once: [`Output::End`] is the last output, with a [`HelperError`] whose
//!    [kind](HelperError::kind) tells the owner what to do. The machine never starts anything
//!    again (ADR 0003).
//!
//! # What the helper may send
//!
//! The helper's lines are not trusted. Each of these ends the helper as a protocol error
//! ([`Violation`]), and none makes the machine keep more than it is built for:
//! - a line over 16 KiB or with a byte that is not printable ASCII, a line that is not as the
//!   protocol says ([`message::parse`]);
//! - a first line that is not the greeting, a second greeting;
//! - a line for a request that is not open, or of a kind its request does not have;
//! - more than [`APPS_MAX`] apps or [`INPUTS_MAX`] inputs in one answer, or another number than
//!   its end announces;
//! - an image of another kind or hash than asked for, with more or fewer bytes than announced, or
//!   whose bytes do not have the announced hash.
//!
//! **What the helper passes on from the TV does not end it.** An `app`, an `input` or a `media`
//! line whose package, activity or identifier the crate does not take
//! ([`Message::Unread`]) is left out: the list is answered without
//! that entry, the event is not told, and [`Machine::unread`] counts it. One odd app on a TV
//! must not cost the helper at every start. An entry that is left out still counts for the most
//! entries of its list and for the number its end announces.
//!
//! The machine keeps one line being read, the entries of the open lists, the bytes of the open
//! images (at most [`IMAGE_MAX`] each) and [`ERROR_TEXT_MAX`] bytes of error text.
//!
//! Nothing of a line is logged but its kind and its size (design D17).

use std::borrow::Cow;
use std::fmt;
use std::time::{Duration, Instant};

use bytes::Bytes;
use tracing::{debug, trace};

use super::line::{LineError, LineReader, Origin};
use super::message::{
    self, APPS_MAX, App, Capability, Failure, Foreground, HelperInfo, INPUTS_MAX, Image, ImageHash,
    ImageHeader, ImageKind, Malformed, MediaSession, Message, PROTOCOL_VERSION, Request, SessionId,
    TvInput,
};
use crate::Error;
use crate::core::liveness::IDLE_LIMIT;

#[cfg(doc)]
use super::message::IMAGE_MAX;

/// How long the helper may take from the start of its command to its greeting: 20 s.
pub const GREETING_TIME: Duration = Duration::from_secs(20);

/// How long the helper may take to answer a request, from the line written to the end of its
/// answer: 30 s. A helper that takes longer hangs, and is ended.
///
/// Longer than the silence that ends the connection ([`IDLE_LIMIT`]): a TV that is silent for a
/// while is not a helper that hangs, and whether it is gone is the connection's to say.
pub const ANSWER_TIME: Duration = Duration::from_secs(30);

const _: () = assert!(ANSWER_TIME.as_secs() > IDLE_LIMIT.as_secs());

/// The exit code of the helper's process when Android's system process is gone (it restarted,
/// for example): everything the helper held of Android is dead, so it ends, with one line of
/// error text. A new helper works again once Android has started again, so this is never "the
/// helper cannot run on this TV", also not before the greeting.
pub const EXIT_SYSTEM_GONE: u8 = 69;

/// The exit code of the helper's process for an error it could not handle, with one line of
/// error text: a line of the client it cannot answer, or a fault of its own.
pub const EXIT_ERROR: u8 = 70;

/// The exit code of the helper's process when it got no context as the shell user, with one line
/// of error text: the TV's Android does not let it in.
pub const EXIT_NO_CONTEXT: u8 = 71;

/// Whether an exit code is one the helper's own program ends with: the process that ended was
/// the helper, so its file is what it should be and need not be written again.
#[must_use]
pub const fn is_helpers_own(exit_code: u8) -> bool {
    matches!(exit_code, EXIT_SYSTEM_GONE | EXIT_ERROR | EXIT_NO_CONTEXT)
}

/// After this time without a line written to the helper the machine writes a `ping`: 30 s. The
/// helper exits by itself after 90 s without a line.
pub const PING_AFTER: Duration = Duration::from_secs(30);

/// The most requests of the caller that wait for their answer at once. A further one is refused
/// as busy. The machine's own `ping` is not counted.
pub const REQUESTS_MAX: usize = 4;

/// The most bytes of the helper's error text that are kept, for the error value. The rest is
/// counted and dropped.
pub const ERROR_TEXT_MAX: usize = 1024;

/// How long a helper that was asked to exit may take for it: 2 s. Then its stream is closed.
pub const CLOSE_TIME: Duration = Duration::from_secs(2);

/// The number the caller gives a request, to find its answer.
pub type RequestId = u64;

/// What the helper wrote to its standard error: one line that names a Java exception when the
/// helper could not start or go on. It is the TV's text: shown to a person who asks for it
/// (`atv-probe`), never logged, and never in a `Debug` or `Display` output (design D17).
#[derive(Clone, PartialEq, Eq, Default)]
pub struct ErrorText {
    kept: Vec<u8>,
    total: usize,
}

impl ErrorText {
    /// The first [`ERROR_TEXT_MAX`] bytes, as text. A byte that is not UTF-8 becomes the
    /// replacement character.
    #[must_use]
    pub fn text(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.kept)
    }

    /// The first [`ERROR_TEXT_MAX`] bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.kept
    }

    /// The bytes the helper wrote in all.
    #[must_use]
    pub fn total(&self) -> usize {
        self.total
    }

    /// Whether the helper wrote no error text.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.total == 0
    }

    fn add(&mut self, bytes: &[u8]) {
        self.total = self.total.saturating_add(bytes.len());
        let room = ERROR_TEXT_MAX - self.kept.len();
        self.kept.extend_from_slice(&bytes[..bytes.len().min(room)]);
    }
}

/// Never prints the text, only its length (design D17).
impl fmt::Debug for ErrorText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ErrorText({} bytes)", self.total)
    }
}

/// Why a helper ended, or why one request of it failed (design D16). [`HelperError::kind`] tells
/// the owner what to do.
///
/// Its text names the kind and the exit code; the helper's error text is a part of the value
/// ([`HelperError::error_text`]) and of no text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HelperError {
    /// The ADB connection ended, and the helper with it. The error inside is the connection's
    /// reason, with its own kind ([`Error::kind`]).
    #[error("the ADB connection ended: {0}")]
    Connection(Error),
    /// The helper cannot run on this TV: the TV refused or failed a step of its start, or the
    /// process did not greet. The queries of the TV's shell are the fallback; try the helper
    /// again at the next connection at the earliest. **Not to be retried on this connection.**
    #[error("the helper cannot run on this TV: {0}")]
    Unavailable(Unavailable),
    /// The helper ran and ended, or its start was given up for a reason that passes
    /// ([`Ended::NotStarted`]). The connection stays open. **May be retried:** the owner may
    /// start the helper again, with a limit and a delay of its own.
    #[error("the helper ended: {0}")]
    Ended(Ended),
    /// This request failed, and nothing else: the helper stays.
    #[error("the request failed: {0}")]
    Request(RequestError),
    /// The owner closed or dropped the helper. Not a failure.
    #[error("the helper was closed by the caller")]
    Closed,
}

/// What the owner of a helper does with an error (design D16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HelperErrorKind {
    /// The ADB connection ended: as the crate documents for the error inside.
    Connection,
    /// The helper cannot run on this TV: use the shell's queries, and do not start it again on
    /// this connection.
    Unavailable,
    /// The helper ended while the connection stays, or its start was given up for a reason that
    /// passes: start it again if wanted, with a limit and a delay.
    Ended,
    /// One request failed: the helper stays.
    Request,
    /// Closed by the caller: nothing to do.
    Closed,
}

impl HelperErrorKind {
    /// Whether a helper can end with this kind. The other kind is that of a single request.
    #[must_use]
    pub const fn ends_helper(self) -> bool {
        !matches!(self, Self::Request)
    }
}

impl HelperError {
    /// What the owner of the helper does with this error.
    #[must_use]
    pub fn kind(&self) -> HelperErrorKind {
        match self {
            Self::Connection(_) => HelperErrorKind::Connection,
            Self::Unavailable(_) => HelperErrorKind::Unavailable,
            Self::Ended(_) => HelperErrorKind::Ended,
            Self::Request(_) => HelperErrorKind::Request,
            Self::Closed => HelperErrorKind::Closed,
        }
    }

    /// The exit code of the helper's process, if it exited and the TV told the code: 0 after
    /// the end of its input or 90 s without a line, [`EXIT_SYSTEM_GONE`] (69) when Android's
    /// system process is gone, [`EXIT_ERROR`] (70) for an error it could not handle,
    /// [`EXIT_NO_CONTEXT`] (71) when it got no context as the shell user. Another code is
    /// `app_process`'s or the shell's.
    #[must_use]
    pub fn exit_code(&self) -> Option<u8> {
        match self {
            Self::Unavailable(Unavailable::Exited { exit_code, .. })
            | Self::Ended(Ended::Exited { exit_code, .. }) => *exit_code,
            _ => None,
        }
    }

    /// What the helper's process wrote to its standard error before it ended, if it ended by
    /// itself. Not for a log (design D17).
    #[must_use]
    pub fn error_text(&self) -> Option<&ErrorText> {
        match self {
            Self::Unavailable(Unavailable::Exited { error_text, .. })
            | Self::Ended(Ended::Exited { error_text, .. }) => Some(error_text),
            _ => None,
        }
    }
}

/// Why the helper cannot run on a TV. None of these is retried on the same connection: each is
/// an answer of the TV, or the lack of one from the helper's own process, that a second try
/// would get again.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Unavailable {
    /// The TV has no `shell_v2`: the helper needs its output and error text apart, an exit code
    /// and a standard input without a terminal. Nothing was sent to the TV.
    #[error("the TV has no separated command output (shell_v2)")]
    NotSupported,
    /// The TV did not take the helper's file: it refused the stream of the write or did not
    /// confirm the file (no room, no right to write), or the client cannot write a file to it.
    /// The client's error says which. An error of the client that passes (busy, no answer in
    /// time) is not this but [`Ended::NotStarted`].
    #[error("its file was not written: {0}")]
    Install(Error),
    /// The TV refused the stream of the helper's command; the client's error says why. An error
    /// of the client that passes (busy, no answer in time) is not this but
    /// [`Ended::NotStarted`].
    #[error("its command was not started: {0}")]
    Start(Error),
    /// The process ended before its greeting, also after the file was written again. Not with
    /// [`EXIT_SYSTEM_GONE`]: that is [`Ended::Exited`].
    #[error("its process ended before its greeting (exit code {exit_code:?})")]
    Exited {
        /// The exit code; `None` if the TV closed the command's stream without one.
        exit_code: Option<u8>,
        /// What the process wrote to its standard error.
        error_text: ErrorText,
    },
    /// No greeting within the limit.
    #[error("no greeting within {0:?}")]
    NoGreeting(Duration),
    /// The helper greets with another version of the protocol than the crate's.
    #[error("it speaks version {helper} of the protocol, not {PROTOCOL_VERSION}")]
    OtherVersion {
        /// The version of the greeting.
        helper: u32,
    },
}

/// Why a helper that ran has ended, or why its start was given up without an answer of the TV
/// that says the helper cannot run there. Each of these may be followed by another start, with a
/// limit and a delay of the owner's own.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Ended {
    /// A step of the start (the check for the file, its write, the start of the command) ended
    /// with an error of the client that passes: the connection had no room for it or was not
    /// open yet ([`Error::Busy`], [`Error::NotReady`]), or the TV did not answer in time
    /// ([`Error::NoAnswer`]), as a TV does that is busy with its own start. Nothing of the
    /// helper runs; a file that was written stays. It says nothing about whether the helper can
    /// run on this TV, so it is not [`Unavailable`].
    #[error("its start was given up: {0}")]
    NotStarted(Error),
    /// The process exited or was killed; also before its greeting, if it exited with
    /// [`EXIT_SYSTEM_GONE`]. After that code, start the helper again only after some seconds:
    /// Android takes that long to start again, and a helper that is started meanwhile may end
    /// without a context ([`EXIT_NO_CONTEXT`]), which is "unavailable".
    #[error("its process ended (exit code {exit_code:?})")]
    Exited {
        /// The exit code; `None` if the TV closed the command's stream without one.
        exit_code: Option<u8>,
        /// What the process wrote to its standard error.
        error_text: ErrorText,
    },
    /// A line of the helper broke the protocol. The client closed its stream.
    #[error("protocol error: {0}")]
    Protocol(Violation),
    /// The helper did not answer a request, or the machine's `ping`, in time: it hangs. The
    /// client closed its stream.
    #[error("no answer to \"{request}\" within {limit:?}")]
    NoAnswer {
        /// The kind of the request.
        request: &'static str,
        /// The limit that passed.
        limit: Duration,
    },
    /// The stream of the helper's command ended for a reason of the client that is not the end
    /// of the connection: a line the TV did not take in time, for example.
    #[error("its stream ended: {0}")]
    Stream(Error),
}

/// How a line of the helper broke the protocol. Nothing of the line is in it but the kind of a
/// line the crate knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Violation {
    /// More than 16 KiB without a line end.
    #[error("a line over 16 KiB")]
    LineTooLong,
    /// A byte that is not printable ASCII.
    #[error("a byte that is not printable ASCII")]
    NotPrintable,
    /// A line that is not as the protocol says; its kind, if it has one the crate knows.
    #[error("{0} that cannot be read")]
    Malformed(&'static str),
    /// The first line is not the greeting; its kind.
    #[error("\"{0}\" before the greeting")]
    NotGreeted(&'static str),
    /// A greeting after the first line.
    #[error("a second greeting")]
    SecondGreeting,
    /// A line for a request that is not open; its kind.
    #[error("\"{0}\" for a request that is not open")]
    NotOpen(&'static str),
    /// A line of a kind the answer to its request does not have.
    #[error("\"{line}\" in the answer to \"{request}\"")]
    Unexpected {
        /// The kind of the line.
        line: &'static str,
        /// The kind of the request.
        request: &'static str,
    },
    /// More entries than a list may have.
    #[error("more than {limit} entries in the answer to \"{request}\"")]
    TooManyEntries {
        /// The kind of the request.
        request: &'static str,
        /// The most entries of its answer.
        limit: usize,
    },
    /// The end of a list announces another number of entries than were sent, or none.
    #[error("the answer to \"{request}\" ends with another number of entries than it has")]
    Count {
        /// The kind of the request.
        request: &'static str,
    },
    /// The end of an answer without what its request asked for.
    #[error("the answer to \"{request}\" ends without its value")]
    Incomplete {
        /// The kind of the request.
        request: &'static str,
    },
    /// An image that is not what was asked for or announced; the text says how.
    #[error("an image with {0}")]
    Image(&'static str),
}

/// Why one request failed while the helper stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RequestError {
    /// [`REQUESTS_MAX`] requests wait for their answer. Nothing was written.
    #[error("busy: too many requests wait for the helper")]
    Busy,
    /// The helper lacks the capability on this TV ([`HelperInfo::missing`] says why). Nothing
    /// was written. The query of the TV's shell is the fallback, where there is one.
    #[error("the helper cannot do that on this TV")]
    Unsupported,
    /// The app is not there, or has no image of the kind.
    #[error("not found")]
    NotFound,
    /// The image stays over 128 KiB also at half its size.
    #[error("the image is too large")]
    TooLarge,
    /// The session is not reported any more, or shows another image by now.
    #[error("the session or its image is gone")]
    Gone,
    /// Android failed the request on the TV.
    #[error("the TV failed the request")]
    Failed,
    /// The helper did not take the request as one of the protocol: a fault of the crate.
    #[error("the helper did not understand the request")]
    Rejected,
    /// An argument the crate does not send; the text says which. Nothing was written.
    #[error("not allowed: {0}")]
    NotAllowed(&'static str),
}

/// The answer to a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// The helper did it: the answer to `ping` and `watch`.
    Done,
    /// The launcher's apps, at most [`APPS_MAX`].
    Apps(Vec<App>),
    /// The TV's inputs, at most [`INPUTS_MAX`].
    Inputs(Vec<TvInput>),
    /// An image, whole and checked.
    Image(Image),
    /// The app in front.
    Foreground(Foreground),
}

/// What the helper says by itself, once it was asked to watch.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Event {
    /// The app in front or the use of the TV changed, or the watch began.
    Foreground(Foreground),
    /// A media session is new or changed: its whole state.
    Media(Box<MediaSession>),
    /// A media session is no longer active.
    MediaGone(SessionId),
    /// This many events were dropped before this one, because the caller did not take them
    /// while an answer was awaited, or because the helper ended while they waited for room.
    /// What the caller knows of the TV may be out of date: it forgets the sessions it knows and
    /// asks to watch again, which makes the helper tell the current state. Never from the
    /// machine: the layer that queues the events puts it in.
    Missed(u32),
}

/// What the machine is given, next to the bytes of the helper's output. Its `Debug` output shows
/// the size of the helper's error text and not the text (design D17).
pub enum Input<'a> {
    /// The helper wrote to its standard error.
    ErrorText(&'a [u8]),
    /// The helper's process exited with this code.
    Exit(u8),
    /// The stream of the helper's command ended: `None` if the TV closed it, else the client's
    /// error.
    StreamEnded(Option<Error>),
    /// A request of the caller, with the number its answer comes back with.
    Request(RequestId, Request),
    /// The caller closes the helper: it is asked to exit, and has [`CLOSE_TIME`] for it.
    Close,
    /// The caller dropped the helper: it ends at once, and nothing is written.
    Shutdown,
    /// The time [`Machine::deadline`] named has come.
    Tick,
}

impl fmt::Debug for Input<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ErrorText(text) => write!(f, "ErrorText({} bytes)", text.len()),
            Self::Exit(code) => write!(f, "Exit({code})"),
            Self::StreamEnded(error) => f.debug_tuple("StreamEnded").field(error).finish(),
            Self::Request(id, request) => {
                f.debug_tuple("Request").field(id).field(request).finish()
            }
            Self::Close => f.write_str("Close"),
            Self::Shutdown => f.write_str("Shutdown"),
            Self::Tick => f.write_str("Tick"),
        }
    }
}

/// What the machine asks its layer to do. Its `Debug` output shows the kind and the size of a
/// line to write and not the line (design D17).
#[derive(Clone, PartialEq)]
pub enum Output {
    /// Write this line, with its line end, to the helper's standard input. Lines are written in
    /// the order they come out.
    Write(String),
    /// The helper greeted: it runs, and takes requests.
    Ready(HelperInfo),
    /// The answer to the request with this number.
    Answer(RequestId, Result<Reply, HelperError>),
    /// The helper said something by itself.
    Event(Event),
    /// The helper ended, for this reason; the last output. The layer closes the command's
    /// stream, which makes the TV end the process if it still runs.
    End(HelperError),
}

impl fmt::Debug for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Write(line) => {
                // `<number> <kind>…`: the kind is a word of the crate.
                let kind = line.split([' ', '\n']).nth(1).unwrap_or_default();
                write!(f, "Write({kind}, {} bytes)", line.len())
            }
            Self::Ready(info) => f.debug_tuple("Ready").field(info).finish(),
            Self::Answer(id, answer) => f.debug_tuple("Answer").field(id).field(answer).finish(),
            Self::Event(event) => f.debug_tuple("Event").field(event).finish(),
            Self::End(reason) => f.debug_tuple("End").field(reason).finish(),
        }
    }
}

/// A request that waits for its answer.
struct Open {
    /// Its number on the wire.
    number: u32,
    /// The caller's number; `None` for the machine's own `ping`.
    caller: Option<RequestId>,
    /// The kind of the request.
    kind: &'static str,
    /// When the helper counts as hanging.
    deadline: Instant,
    collected: Collected,
    /// The entries of its list that were left out, which its end counts too.
    unread: usize,
}

/// What an answer holds so far.
enum Collected {
    /// Nothing but its end: `ping`, `watch`.
    Nothing,
    Apps(Vec<App>),
    Inputs(Vec<TvInput>),
    /// The app in front comes with the end.
    Foreground,
    Image {
        kind: ImageKind,
        /// The hash that was asked for, of artwork.
        asked: Option<ImageHash>,
        header: Option<ImageHeader>,
        bytes: Vec<u8>,
    },
}

enum Phase {
    /// Until the greeting, which is due at this time.
    Greeting(Instant),
    Running,
    /// Asked to exit; the stream is closed at this time at the latest.
    Closing(Instant),
    Ended(HelperError),
}

/// The client's side of one run of the helper. See the [module](self).
pub struct Machine {
    reader: LineReader,
    phase: Phase,
    info: Option<HelperInfo>,
    /// The requests that wait, in the order they were written.
    open: Vec<Open>,
    /// The number of the next request; `None` when every number was used.
    next_number: Option<u32>,
    /// When the last line was written, or the helper greeted.
    last_written: Instant,
    error_text: ErrorText,
    /// The entries and events that were left out.
    unread: u64,
}

/// Shows the state, and nothing a helper sent.
impl fmt::Debug for Machine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let phase = match &self.phase {
            Phase::Greeting(_) => "greeting",
            Phase::Running => "running",
            Phase::Closing(_) => "closing",
            Phase::Ended(_) => "ended",
        };
        f.debug_struct("Machine")
            .field("phase", &phase)
            .field("open", &self.open.len())
            .field("buffered", &self.reader.buffered())
            .field("error_text", &self.error_text)
            .finish_non_exhaustive()
    }
}

impl Machine {
    /// A machine for a helper whose command was started at `now`.
    #[must_use]
    pub fn new(now: Instant) -> Self {
        Self {
            reader: LineReader::new(),
            phase: Phase::Greeting(now + GREETING_TIME),
            info: None,
            open: Vec::new(),
            next_number: Some(1),
            last_written: now,
            error_text: ErrorText::default(),
            unread: 0,
        }
    }

    /// Takes output of the helper from the front of `bytes`: every line up to and with the first
    /// that gives an [`Output::Event`], or all of it. What it did not take stays in `bytes`;
    /// give it again once the event is passed on. So a layer that queues events for its caller
    /// holds one at a time, however many lines the TV sent at once.
    ///
    /// The bytes may be cut anywhere. After the end nothing is taken and `bytes` is emptied.
    pub fn receive(&mut self, bytes: &mut &[u8], now: Instant) -> Vec<Output> {
        let mut out = Vec::new();
        loop {
            if self.has_ended() {
                *bytes = &[];
                break;
            }
            match self.reader.next_line(bytes) {
                Ok(Some(line)) => {
                    if self.on_line(&line, now, &mut out) {
                        break;
                    }
                }
                Ok(None) => break,
                Err(LineError::TooLong) => self.violation(Violation::LineTooLong, &mut out),
                Err(LineError::NotPrintable) => self.violation(Violation::NotPrintable, &mut out),
            }
        }
        out
    }

    /// Takes an input and returns what to do.
    pub fn handle(&mut self, input: Input<'_>, now: Instant) -> Vec<Output> {
        let mut out = Vec::new();
        match input {
            Input::ErrorText(bytes) => {
                if !self.has_ended() {
                    trace!(len = bytes.len(), "error text of the helper");
                    self.error_text.add(bytes);
                }
            }
            Input::Exit(code) => self.on_exit(Some(code), &mut out),
            Input::StreamEnded(None) => self.on_exit(None, &mut out),
            Input::StreamEnded(Some(error)) => match self.phase {
                Phase::Greeting(_) | Phase::Running => {
                    let reason = if error.kind().ends_connection() {
                        HelperError::Connection(error)
                    } else {
                        HelperError::Ended(Ended::Stream(error))
                    };
                    self.end(reason, &mut out);
                }
                Phase::Closing(_) => self.end(HelperError::Closed, &mut out),
                Phase::Ended(_) => {}
            },
            Input::Request(id, request) => {
                if let Err(error) = self.on_request(id, request, now, &mut out) {
                    out.push(Output::Answer(id, Err(error)));
                }
            }
            Input::Close => self.on_close(now, &mut out),
            Input::Shutdown => {
                if !self.has_ended() {
                    self.end(HelperError::Closed, &mut out);
                }
            }
            Input::Tick => self.on_tick(now, &mut out),
        }
        out
    }

    /// When the machine wants the next [`Input::Tick`]: the earliest of the greeting's limit, the
    /// limits of the open requests, the time of the next `ping`, and the limit of a close.
    /// `None` once the helper has ended.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        match &self.phase {
            Phase::Greeting(deadline) | Phase::Closing(deadline) => Some(*deadline),
            Phase::Running => {
                let ping = self.last_written + PING_AFTER;
                let answers = self.open.iter().map(|open| open.deadline);
                answers.chain([ping]).min()
            }
            Phase::Ended(_) => None,
        }
    }

    /// Whether a line of the helper is awaited: its greeting, the answer to a request or to the
    /// machine's `ping`, or its exit after a close. While it is, the layer has to go on reading
    /// the helper's output, also when its caller does not take the events.
    #[must_use]
    pub fn awaits_answer(&self) -> bool {
        match self.phase {
            Phase::Greeting(_) | Phase::Closing(_) => true,
            Phase::Running => !self.open.is_empty(),
            Phase::Ended(_) => false,
        }
    }

    /// Whether the helper has ended. Nothing comes out of the machine any more.
    #[must_use]
    pub fn has_ended(&self) -> bool {
        matches!(self.phase, Phase::Ended(_))
    }

    /// What the helper said in its greeting, once it greeted.
    #[must_use]
    pub fn info(&self) -> Option<&HelperInfo> {
        self.info.as_ref()
    }

    /// How many entries of lists and events were left out so far, because the package, the
    /// activity or the identifier the TV gave for them is none the crate takes. What a caller
    /// got is then less than what the TV has.
    #[must_use]
    pub fn unread(&self) -> u64 {
        self.unread
    }

    /// The requests of the caller that wait for their answer: at most [`REQUESTS_MAX`].
    #[must_use]
    pub fn in_flight(&self) -> usize {
        self.open
            .iter()
            .filter(|open| open.caller.is_some())
            .count()
    }

    /// A line of the helper. Returns whether it gave an event.
    fn on_line(&mut self, line: &str, now: Instant, out: &mut Vec<Output>) -> bool {
        let greeting = match self.phase {
            Phase::Greeting(_) => true,
            Phase::Running => false,
            Phase::Closing(_) => {
                trace!(
                    len = line.len(),
                    "a line of a helper that was asked to exit, dropped"
                );
                return false;
            }
            Phase::Ended(_) => return false,
        };
        let message = match message::parse(line) {
            Ok(message) => message,
            Err(Malformed(kind)) => {
                self.violation(Violation::Malformed(kind), out);
                return false;
            }
        };
        let kind = message.kind();
        trace!(kind, len = line.len(), "a line of the helper");
        let event = match message {
            Message::Hello(info) if greeting => {
                debug!(
                    helper = %info.helper,
                    sdk = info.sdk,
                    "the helper greeted"
                );
                for &capability in Capability::ALL {
                    if let Some(reason) = info.missing(capability) {
                        debug!(
                            ?capability,
                            ?reason,
                            "a capability the helper lacks on this TV"
                        );
                    }
                }
                self.phase = Phase::Running;
                self.last_written = now;
                self.info = Some(info.clone());
                out.push(Output::Ready(info));
                return false;
            }
            Message::OtherVersion(helper) if greeting => {
                debug!(helper, "the helper speaks another version of the protocol");
                let reason = Unavailable::OtherVersion { helper };
                self.end(HelperError::Unavailable(reason), out);
                return false;
            }
            _ if greeting => {
                self.violation(Violation::NotGreeted(kind), out);
                return false;
            }
            Message::Hello(_) | Message::OtherVersion(_) => {
                self.violation(Violation::SecondGreeting, out);
                return false;
            }
            Message::Foreground(foreground) => Event::Foreground(foreground),
            Message::Media(session) => Event::Media(Box::new(session)),
            Message::MediaGone(session) => Event::MediaGone(session),
            Message::Unread(Origin::Helper, _) => {
                self.left_out(kind);
                return false;
            }
            Message::Unread(Origin::Request(number), _)
            | Message::Ok(number, _)
            | Message::Failed(number, _)
            | Message::App(number, _)
            | Message::Input(number, _)
            | Message::Image(number, _)
            | Message::Data(number, _) => {
                self.on_answer(number, message, out);
                return false;
            }
        };
        out.push(Output::Event(event));
        true
    }

    /// A line that belongs to a request.
    fn on_answer(&mut self, number: u32, message: Message, out: &mut Vec<Output>) {
        let line = message.kind();
        let Some(index) = self.open.iter().position(|open| open.number == number) else {
            return self.violation(Violation::NotOpen(line), out);
        };
        let open = &mut self.open[index];
        let request = open.kind;
        let unexpected = Violation::Unexpected { line, request };
        let mut left_out = false;
        let step = match (message, &mut open.collected) {
            // Only the machine's own request has no caller, and the helper never fails it.
            (Message::Failed(..), _) if open.caller.is_none() => Err(unexpected),
            (Message::Failed(_, failure), _) => Ok(Some(Err(failed(failure)))),
            (Message::App(_, app), Collected::Apps(apps)) => {
                if apps.len() + open.unread < APPS_MAX {
                    apps.push(app);
                    Ok(None)
                } else {
                    let limit = APPS_MAX;
                    Err(Violation::TooManyEntries { request, limit })
                }
            }
            (Message::Input(_, input), Collected::Inputs(inputs)) => {
                if inputs.len() + open.unread < INPUTS_MAX {
                    inputs.push(input);
                    Ok(None)
                } else {
                    let limit = INPUTS_MAX;
                    Err(Violation::TooManyEntries { request, limit })
                }
            }
            // An entry that is left out is an entry of its list all the same.
            (Message::Unread(_, "app"), Collected::Apps(apps)) => {
                if apps.len() + open.unread < APPS_MAX {
                    open.unread += 1;
                    left_out = true;
                    Ok(None)
                } else {
                    let limit = APPS_MAX;
                    Err(Violation::TooManyEntries { request, limit })
                }
            }
            (Message::Unread(_, "input"), Collected::Inputs(inputs)) => {
                if inputs.len() + open.unread < INPUTS_MAX {
                    open.unread += 1;
                    left_out = true;
                    Ok(None)
                } else {
                    let limit = INPUTS_MAX;
                    Err(Violation::TooManyEntries { request, limit })
                }
            }
            (
                Message::Image(_, announced),
                Collected::Image {
                    kind,
                    asked,
                    header,
                    bytes,
                },
            ) => {
                if header.is_some() {
                    Err(Violation::Image("a second announcement"))
                } else if announced.kind != *kind {
                    Err(Violation::Image("another kind than was asked for"))
                } else if asked.is_some_and(|asked| asked != announced.hash) {
                    Err(Violation::Image("another hash than was asked for"))
                } else {
                    // Within the bound of an image: the line was read with it.
                    bytes.reserve_exact(announced.size);
                    *header = Some(announced);
                    Ok(None)
                }
            }
            (Message::Data(_, data), Collected::Image { header, bytes, .. }) => match header {
                None => Err(Violation::Image("bytes before its announcement")),
                Some(header) if bytes.len() + data.len() > header.size => {
                    Err(Violation::Image("more bytes than announced"))
                }
                Some(_) => {
                    bytes.extend_from_slice(&data);
                    Ok(None)
                }
            },
            (Message::Ok(_, done), collected) => {
                let collected = std::mem::replace(collected, Collected::Nothing);
                match collected {
                    Collected::Nothing => Ok(Some(Ok(Reply::Done))),
                    Collected::Apps(apps) if count_is(done.count, apps.len() + open.unread) => {
                        Ok(Some(Ok(Reply::Apps(apps))))
                    }
                    Collected::Inputs(inputs)
                        if count_is(done.count, inputs.len() + open.unread) =>
                    {
                        Ok(Some(Ok(Reply::Inputs(inputs))))
                    }
                    Collected::Apps(_) | Collected::Inputs(_) => Err(Violation::Count { request }),
                    Collected::Foreground => match done.foreground {
                        Some(foreground) => Ok(Some(Ok(Reply::Foreground(foreground)))),
                        None => Err(Violation::Incomplete { request }),
                    },
                    Collected::Image { header, bytes, .. } => {
                        whole_image(header, bytes).map(|image| Some(Ok(Reply::Image(image))))
                    }
                }
            }
            _ => Err(unexpected),
        };
        if left_out {
            self.left_out(line);
        }
        match step {
            Ok(None) => {}
            Ok(Some(result)) => {
                let open = self.open.remove(index);
                match open.caller {
                    Some(caller) => {
                        debug!(request, number, ok = result.is_ok(), "the helper answered");
                        out.push(Output::Answer(caller, result));
                    }
                    None => trace!(number, "the helper answered the ping"),
                }
            }
            Err(violation) => self.violation(violation, out),
        }
    }

    /// A request of the caller: checked, numbered and written, or the reason it is not.
    fn on_request(
        &mut self,
        id: RequestId,
        request: Request,
        now: Instant,
        out: &mut Vec<Output>,
    ) -> Result<(), HelperError> {
        let not_allowed = |text| HelperError::Request(RequestError::NotAllowed(text));
        match &self.phase {
            Phase::Running => {}
            Phase::Greeting(_) => return Err(not_allowed("a request before the greeting")),
            Phase::Closing(_) => return Err(HelperError::Closed),
            Phase::Ended(reason) => return Err(reason.clone()),
        }
        let collected = match &request {
            Request::Ping | Request::Watch { .. } => Collected::Nothing,
            Request::Apps => Collected::Apps(Vec::new()),
            Request::Inputs => Collected::Inputs(Vec::new()),
            Request::Foreground => Collected::Foreground,
            Request::Image { kind, .. } => Collected::Image {
                kind: ImageKind::from(*kind),
                asked: None,
                header: None,
                bytes: Vec::new(),
            },
            Request::Artwork { hash, .. } => Collected::Image {
                kind: ImageKind::Artwork,
                asked: Some(*hash),
                header: None,
                bytes: Vec::new(),
            },
            Request::Bye => return Err(not_allowed("the helper is asked to exit by closing it")),
        };
        request
            .check()
            .map_err(|message::NotAllowed(text)| not_allowed(text))?;
        let info = self.info.as_ref();
        let lacks = |capability: &Capability| !info.is_some_and(|info| info.has(*capability));
        if request.capabilities().iter().any(lacks) {
            debug!(
                request = request.kind(),
                "a request the helper cannot do on this TV, not written"
            );
            return Err(HelperError::Request(RequestError::Unsupported));
        }
        if self.in_flight() >= REQUESTS_MAX {
            return Err(HelperError::Request(RequestError::Busy));
        }
        let Some(number) = self.number() else {
            return Err(HelperError::Request(RequestError::Busy));
        };
        let kind = request.kind();
        debug!(request = kind, number, "a request to the helper");
        self.open.push(Open {
            number,
            caller: Some(id),
            kind,
            deadline: now + ANSWER_TIME,
            collected,
            unread: 0,
        });
        self.last_written = now;
        out.push(Output::Write(request.line(number)));
        Ok(())
    }

    /// The next request number; `None` when every number was used.
    fn number(&mut self) -> Option<u32> {
        let number = self.next_number?;
        self.next_number = number.checked_add(1);
        Some(number)
    }

    fn on_close(&mut self, now: Instant, out: &mut Vec<Output>) {
        match self.phase {
            Phase::Running => {
                debug!("the caller closes the helper");
                for open in self.open.drain(..) {
                    if let Some(caller) = open.caller {
                        out.push(Output::Answer(caller, Err(HelperError::Closed)));
                    }
                }
                if let Some(number) = self.number() {
                    out.push(Output::Write(Request::Bye.line(number)));
                }
                self.phase = Phase::Closing(now + CLOSE_TIME);
            }
            // It reads no request yet: its stream is closed.
            Phase::Greeting(_) => self.end(HelperError::Closed, out),
            Phase::Closing(_) | Phase::Ended(_) => {}
        }
    }

    fn on_tick(&mut self, now: Instant, out: &mut Vec<Output>) {
        match self.phase {
            Phase::Greeting(deadline) if now >= deadline => {
                let reason = Unavailable::NoGreeting(GREETING_TIME);
                self.end(HelperError::Unavailable(reason), out);
            }
            Phase::Closing(deadline) if now >= deadline => {
                debug!("the helper did not exit in time; its stream is closed");
                self.end(HelperError::Closed, out);
            }
            Phase::Running => {
                if let Some(late) = self.open.iter().find(|open| now >= open.deadline) {
                    let reason = Ended::NoAnswer {
                        request: late.kind,
                        limit: ANSWER_TIME,
                    };
                    self.end(HelperError::Ended(reason), out);
                } else if now >= self.last_written + PING_AFTER {
                    // Also when every number was used and no ping can be written: the helper then
                    // exits by itself, and the machine does not ask for this tick again at once.
                    self.last_written = now;
                    if let Some(number) = self.number() {
                        trace!(number, "a ping after {PING_AFTER:?} without a line written");
                        self.open.push(Open {
                            number,
                            caller: None,
                            kind: Request::Ping.kind(),
                            deadline: now + ANSWER_TIME,
                            collected: Collected::Nothing,
                            unread: 0,
                        });
                        out.push(Output::Write(Request::Ping.line(number)));
                    }
                }
            }
            Phase::Greeting(_) | Phase::Closing(_) | Phase::Ended(_) => {}
        }
    }

    /// The process exited, or its stream was closed by the TV.
    fn on_exit(&mut self, exit_code: Option<u8>, out: &mut Vec<Output>) {
        let error_text = std::mem::take(&mut self.error_text);
        let reason = match self.phase {
            // Android's system process is gone: that passes, and says nothing about the TV.
            Phase::Greeting(_) if exit_code == Some(EXIT_SYSTEM_GONE) => {
                HelperError::Ended(Ended::Exited {
                    exit_code,
                    error_text,
                })
            }
            Phase::Greeting(_) => HelperError::Unavailable(Unavailable::Exited {
                exit_code,
                error_text,
            }),
            Phase::Running => HelperError::Ended(Ended::Exited {
                exit_code,
                error_text,
            }),
            Phase::Closing(_) => HelperError::Closed,
            Phase::Ended(_) => return,
        };
        self.end(reason, out);
    }

    /// A line of the kind `kind` whose entry or event is left out. Nothing of the line is logged
    /// but its kind (design D17).
    fn left_out(&mut self, kind: &'static str) {
        self.unread = self.unread.saturating_add(1);
        debug!(
            kind,
            unread = self.unread,
            "a line of the helper with a name of the TV that cannot be read, left out"
        );
    }

    fn violation(&mut self, violation: Violation, out: &mut Vec<Output>) {
        match self.phase {
            Phase::Greeting(_) | Phase::Running => {
                self.end(HelperError::Ended(Ended::Protocol(violation)), out);
            }
            // What a helper that was asked to exit still writes is not read any more.
            Phase::Closing(_) => self.end(HelperError::Closed, out),
            Phase::Ended(_) => {}
        }
    }

    /// Ends the helper: every request that waits is answered with the reason, and the reason is
    /// the last output.
    fn end(&mut self, reason: HelperError, out: &mut Vec<Output>) {
        debug!(
            kind = ?reason.kind(),
            exit_code = ?reason.exit_code(),
            %reason,
            "the helper ended"
        );
        for open in self.open.drain(..) {
            if let Some(caller) = open.caller {
                out.push(Output::Answer(caller, Err(reason.clone())));
            }
        }
        self.reader = LineReader::new();
        self.phase = Phase::Ended(reason.clone());
        out.push(Output::End(reason));
    }
}

/// The request error of the helper's `error` line.
fn failed(failure: Failure) -> HelperError {
    HelperError::Request(match failure {
        Failure::Unknown | Failure::BadRequest => RequestError::Rejected,
        Failure::Unsupported => RequestError::Unsupported,
        Failure::NotFound => RequestError::NotFound,
        Failure::TooLarge => RequestError::TooLarge,
        Failure::Gone => RequestError::Gone,
        Failure::Failed => RequestError::Failed,
    })
}

/// Whether the end of a list announces the number of entries it has.
fn count_is(announced: Option<u32>, entries: usize) -> bool {
    announced.is_some_and(|announced| usize::try_from(announced).is_ok_and(|n| n == entries))
}

/// The image of an answer that ended, if it is the one that was announced.
fn whole_image(header: Option<ImageHeader>, bytes: Vec<u8>) -> Result<Image, Violation> {
    let header = header.ok_or(Violation::Image("no announcement before the end"))?;
    if bytes.len() != header.size {
        return Err(Violation::Image("fewer bytes than announced"));
    }
    if ImageHash::of(&bytes) != header.hash {
        return Err(Violation::Image(
            "bytes that do not have the announced hash",
        ));
    }
    Ok(Image {
        kind: header.kind,
        format: header.format,
        width: header.width,
        height: header.height,
        hash: header.hash,
        bytes: Bytes::from(bytes),
    })
}
