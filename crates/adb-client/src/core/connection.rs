//! The core of a connection (design D1, D4 to D6 and D10 of the change adb-protocol): a state
//! machine for one connection to a TV's ADB service, without I/O, without a clock and without
//! the client's private key.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The layer creates an [`AdbMachine`] once TCP is connected and calls [`AdbMachine::handle`]
//! with what happened: [`Input::Tick`] right away (the machine then sends its connection
//! message), the bytes of every read, a signature it was asked for, the caller's requests, a
//! tick when [`AdbMachine::deadline`] has passed, and the end of the connection. The machine
//! answers with [`Output`]s for the layer to execute in order: writes, a token to sign, the TV's
//! answer once, events, the results of requests and the end of the connection. The caller ends
//! a connection with [`Input::Shutdown`].
//!
//! # Authorisation (design D4)
//!
//! 1. The machine sends `CNXN`. A TV without authorisation answers `CNXN`: open.
//! 2. Otherwise the TV sends a token. The machine hands it out with [`Output::Sign`] and sends
//!    the signature it gets back with [`Input::Signature`].
//! 3. The TV answers `CNXN` (open), or a further token: it does not know the key.
//! 4. Only if the connection was created with a [`KeyOffer`], the machine then sends the public
//!    form of the key, and the TV shows its dialog. Without one the attempt ends as
//!    [`Error::NotAuthorised`]; with one and no `CNXN` within the offer's wait, as
//!    [`Error::NotConfirmed`].
//! 5. A token while the dialog is awaited is answered with the public form again, at most
//!    [`KEY_OFFER_REPEATS`] times: the daemon of Android 10 and older asks again when the part
//!    of the TV that shows the dialog was not ready for the first offer. The wait does not start
//!    again.
//!
//! A token is signed once on a connection, never twice: the client has one key. A TV that
//! answers with `STLS` ends the attempt as [`Error::TlsRequired`], and nothing more is sent
//! (design D5).
//!
//! **The signature is made by the layer, not here.** Signing draws random numbers for its
//! blinding and takes up to some tens of milliseconds on a small CPU. With the signature as an
//! output and an input, the machine stays a pure function of its inputs, it never holds the
//! private key, and the layer can sign off its event loop
//! (`spawn_blocking(move || key.sign_token(&token))`).
//!
//! # Streams (design D6)
//!
//! Once the connection is open, the caller opens streams with [`Request::Open`], writes to them
//! with [`Request::Write`] and closes them with [`Request::Close`]. What the TV sends on a
//! stream comes as [`Event::Data`]; the TV is told to send more only after
//! [`Input::DataTaken`], so a caller that does not read stops the TV on that stream only. The
//! rules of the streams are those of [`Streams`].
//!
//! # Commands (design D7)
//!
//! - **A short command**, [`Request::Command`]: the machine collects what the command writes up
//!   to the caller's limit, acknowledges the TV's data itself, and answers with
//!   [`Reply::CommandOutput`] when the command exited, its output was cut, or the TV closed the
//!   stream; after the caller's time with [`Error::NoAnswer`]. The stream is closed in each
//!   case; the connection stays. With `shell_v2` the command's standard input is closed when it
//!   starts, so a command that reads it reads the end.
//! - **A long-running command**, [`Request::StartCommand`]: answered with
//!   [`Reply::CommandStarted`] and its stream. What the command writes comes as
//!   [`Event::Output`], its end as [`Event::Exit`] and then [`Event::Closed`]. The TV sends more
//!   only after [`Input::DataTaken`], given once for all the events of one received body.
//!   [`Request::Write`] writes standard input, [`Request::CloseInput`] closes it, and
//!   [`Request::Close`] ends the command.
//! - **A file**, [`Request::WriteFile`]: the command line of design D8 with the content as
//!   standard input, answered with [`Reply::FileWritten`] when the TV confirmed it (design D8).
//!
//! With `shell_v2` output and error text come apart, and an exit code; without it, output is
//! combined, there is no exit code, standard input cannot be closed, and no file is written.
//!
//! # Giving up (design D6, D10)
//!
//! - **A request**, [`Request::Cancel`]: ends a request that waits for the TV (a command, a
//!   file, an open, a start, a write) by closing its stream; the request is answered with
//!   [`Error::Cancelled`] and its place among the streams is free again. The core has no limit
//!   of its own for a write the TV does not acknowledge: the layer cancels it.
//! - **The connection**, [`Input::Shutdown`]: every stream and every waiting request ends with
//!   [`Error::Closed`], and so does the connection. The owner is not told of a failure.
//!
//! # The end
//!
//! [`Output::Close`] is the last output of the call in which the connection ends, and it comes
//! once. Its reason has one of the kinds a connection ends with
//! ([`ErrorKind::ends_connection`]), never one of a single request.
//!
//! # Liveness (design D9)
//!
//! After 10 s without received bytes the machine sends a round trip, a stream to `ping:` in a
//! slot of its own; its time comes as [`Event::RoundTrip`]. After 25 s without received bytes
//! the connection ends as [`Error::Idle`]. See [`liveness`](super::liveness).
//!
//! # Time
//!
//! Every limit is checked against the time passed to [`AdbMachine::handle`];
//! [`AdbMachine::deadline`] is the earliest of them. [`AdbMachine::last_received`] is when the
//! TV was heard last. A limit that has passed acts before the input of the call, with one
//! exception: received bytes count before the silence is checked, however late the layer hands
//! them in.

use std::fmt;
use std::time::{Duration, Instant};

use bytes::Bytes;
use tracing::{debug, trace};

use super::command::{
    Collect, CommandLimits, CommandOutput, Progress, Reader, Running, SHELL_V2, check_command,
    check_limits, destination,
};
use super::description::SystemDescription;
use super::file::{FILE_TIME, FileWrite, check as check_file, command_line};
use super::liveness::{IDLE_LIMIT, Liveness, ROUND_TRIP_DESTINATION};
use super::message::{
    AUTH_PUBLIC_KEY, AUTH_SIGNATURE, AUTH_TOKEN, Command, Decoder, MAX_BODY, MIN_PEER_BODY,
    Message, VERSION, checksum_required, connection_max_body,
};
use super::shell::{Channel, PACKET_HEADER_LEN, PacketError, Piece, program_of, stdin_packets};
use super::stream::{StreamEvent, StreamId, Streams, WriteTag, service_of};
use crate::{Error, ErrorKind, Key, ProtocolError, TOKEN_LEN};

/// Limit for the TV's first answer to the connection message, and for its answer to the
/// signature. When it passes, the attempt has failed ([`Error::Timeout`]).
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);

/// The longest wait for the dialog on the TV a caller may give with a [`KeyOffer`]: 1 h.
pub const MAX_OFFER_WAIT: Duration = Duration::from_secs(60 * 60);

/// How often the public form of the key is sent again for a token of the TV while the dialog is
/// awaited (design D4). Further tokens are not answered; the wait goes on.
pub const KEY_OFFER_REPEATS: u8 = 3;

/// The largest body the client announces in its connection message.
const ANNOUNCED_BODY: u32 = MAX_BODY as u32;

/// The tag of a write the core makes itself, on a stream the core reads itself: the content of a
/// file, the end of a short command's standard input. Never told to the caller; a request of
/// the caller with this number is told apart by its stream.
const CORE_WRITE: WriteTag = 0;

/// Identifies a request, to match its result and to give it up ([`Request::Cancel`]). The layer
/// numbers its requests; a number is not used again while its request is not answered.
pub type RequestId = u64;

/// The token of a TV's `AUTH` message, to be signed with [`Key::sign_token`]. Not for the log
/// (design D11).
pub type Token = [u8; TOKEN_LEN];

/// The offer of the client's key to a TV that does not know it (design D4).
///
/// A TV that gets the public form of a key shows the dialog "Allow USB debugging?". A
/// connection is therefore created with an offer only when its caller asked for one, for this
/// connection: while the user is in the setup. Without an offer nothing appears on the TV.
#[derive(Clone, PartialEq, Eq)]
pub struct KeyOffer {
    /// The public form of the key with its name, as a TV stores it (design D3).
    public_form: String,
    /// How long the TV's answer to the offer is awaited.
    wait: Duration,
}

impl KeyOffer {
    /// The offer of `key` under `name`, which the TV shows and stores with the key. `wait` is the
    /// time the user has to confirm the dialog on the TV, at most [`MAX_OFFER_WAIT`]; when it
    /// passes without the TV's answer, the attempt ends as [`Error::NotConfirmed`].
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidRequest`] if the wait is longer than [`MAX_OFFER_WAIT`];
    /// - [`Error::Name`] if the name is not allowed ([`Key::public_form`]).
    pub fn new(key: &Key, name: &str, wait: Duration) -> Result<Self, Error> {
        // A wait without a bound, added to the current time, would be a time that cannot be.
        if wait > MAX_OFFER_WAIT {
            return Err(Error::InvalidRequest("a wait for the dialog over 1 h"));
        }
        Ok(Self {
            public_form: key.public_form(name)?,
            wait,
        })
    }

    /// How long the TV's answer to the offer is awaited.
    #[must_use]
    pub fn wait(&self) -> Duration {
        self.wait
    }

    /// The body of the message that offers the key: the public form and a closing zero byte.
    fn body(&self) -> Vec<u8> {
        let mut body = Vec::with_capacity(self.public_form.len() + 1);
        body.extend_from_slice(self.public_form.as_bytes());
        body.push(0);
        body
    }
}

impl fmt::Debug for KeyOffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyOffer")
            .field("wait", &self.wait)
            .finish_non_exhaustive()
    }
}

/// What the machine needs to know about the connection attempt.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// The offer of the key, if the caller asked to offer it on this connection. `None`: a TV
    /// that does not know the key ends the attempt as [`Error::NotAuthorised`], without a
    /// dialog.
    pub offer: Option<KeyOffer>,
}

/// How the TV came to open the connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Authorisation {
    /// The TV did not ask for authorisation.
    NotAsked,
    /// The TV accepted the signature: it knows the key.
    KnownKey,
    /// The TV did not know the key, it was offered, and the user allowed it on the TV.
    KeyConfirmed,
}

/// What the TV said in its connection message, and what follows for the connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionInfo {
    /// The TV's protocol version.
    pub version: u32,
    /// The largest body of a message on this connection: the smaller of what the client and the
    /// TV announced.
    pub max_body: usize,
    /// The TV's description of itself: its properties and features.
    pub description: SystemDescription,
    /// How the TV came to open the connection.
    pub authorisation: Authorisation,
}

/// A request of the caller. Only an open connection takes requests.
#[derive(Clone, PartialEq, Eq)]
pub enum Request {
    /// Opens a stream to a destination on the TV, for example `shell:ls`. Answered with
    /// [`Reply::Opened`] when the TV opened it.
    Open {
        /// The destination, without a closing zero byte.
        destination: String,
    },
    /// Writes data to a stream. Answered with [`Reply::Written`] when the TV acknowledged all of
    /// it.
    ///
    /// A write ends with the TV's `OKAY`, with the close of its stream
    /// ([`Error::StreamClosed`]), with a [`Request::Cancel`] or with the connection. The core
    /// sets no time for it: a TV that is there and does not acknowledge keeps the write
    /// waiting, and the layer gives it up with [`Request::Cancel`].
    Write {
        /// The stream.
        stream: StreamId,
        /// The data.
        data: Bytes,
    },
    /// Closes a stream, of [`Request::Open`] or [`Request::StartCommand`]; a command on it ends.
    /// Answered with [`Reply::Closed`] at once, also for a stream that is closed already. No
    /// [`Event::Closed`] follows.
    Close {
        /// The stream.
        stream: StreamId,
    },
    /// Runs a short command and collects what it writes, within `limits` (design D7). Answered
    /// with [`Reply::CommandOutput`]: when the command exited, when its output reached the limit
    /// (cut), or when the TV closed the stream (on a TV without `shell_v2`, the end). After the
    /// limit's time with [`Error::NoAnswer`]. The stream is closed in every case.
    ///
    /// The command gets no standard input: with `shell_v2` it is closed when the command starts,
    /// so a command that reads it reads the end. Without `shell_v2` it cannot be closed, and
    /// such a command runs until the limit's time.
    Command {
        /// The command, as the TV's shell runs it. Quote arguments with
        /// [`quote`](super::shell::quote). An empty command, or one of white space only, is
        /// refused as [`Error::InvalidRequest`]: the TV would start a shell that never ends.
        command: String,
        /// The most output and the time.
        limits: CommandLimits,
    },
    /// Starts a long-running command (design D7). Answered with [`Reply::CommandStarted`] when
    /// the TV started it. What it writes comes as [`Event::Output`], its end as [`Event::Exit`]
    /// (with `shell_v2`) and [`Event::Closed`]. On its stream, [`Request::Write`] writes
    /// standard input, [`Request::CloseInput`] closes it, [`Request::Close`] ends the command.
    StartCommand {
        /// The command, as the TV's shell runs it. An empty command, or one of white space
        /// only, is refused as [`Error::InvalidRequest`].
        command: String,
    },
    /// Closes standard input of a long-running command: it reads the end. Answered with
    /// [`Reply::Written`] when the TV acknowledged it, after the writes before it. It ends as a
    /// [`Request::Write`] does.
    ///
    /// [`Error::NotSupported`] on a TV without `shell_v2`, and on a stream of
    /// [`Request::Open`]: that is a stream of bytes, not a command, and its caller writes what
    /// its destination takes as the end of input itself (for `shell,v2`, the packet of
    /// [`PacketKind::CloseStdin`](super::shell::PacketKind::CloseStdin)).
    CloseInput {
        /// The stream of the command.
        stream: StreamId,
    },
    /// Writes a file of at most 1 MiB to the TV (design D8). Answered with
    /// [`Reply::FileWritten`] when the TV confirmed it; [`Error::FileNotWritten`] when it did
    /// not, [`Error::NoAnswer`] after 30 s, [`Error::NotSupported`] on a TV without `shell_v2`.
    /// The path holds the earlier file or none unless the TV confirmed the new one.
    WriteFile {
        /// The path: letters, digits, `.`, `_`, `-` and `/` only
        /// ([`check_path`](super::file::check_path)).
        path: String,
        /// The permission bits, for example `0o644`.
        mode: u32,
        /// The content, any bytes.
        content: Bytes,
    },
    /// Gives up a request that is not answered yet, or the command another request started.
    /// Answered with [`Reply::Cancelled`] at once, also when there is nothing to give up (any
    /// more): the request was answered meanwhile, or never made.
    ///
    /// | `request` is | What happens |
    /// |---|---|
    /// | a [`Request::Command`] or [`Request::WriteFile`] that waits | Its stream is closed; it is answered with [`Error::Cancelled`] |
    /// | a [`Request::Open`] or [`Request::StartCommand`] the TV did not answer | The stream is forgotten, and the TV's late `OKAY` is answered with `CLSE`; the request is answered with [`Error::Cancelled`] |
    /// | a [`Request::StartCommand`] that was answered | The stream of the command is closed, as with [`Request::Close`]; [`Event::Closed`] with [`Error::Cancelled`] follows |
    /// | a [`Request::Write`] or [`Request::CloseInput`] the TV did not acknowledge | Its stream is closed: what the TV took of the write is not known, so nothing can follow it. The write is answered with [`Error::Cancelled`], the other writes of the stream with [`Error::StreamClosed`]; [`Event::Closed`] with [`Error::Cancelled`] follows |
    ///
    /// In every case the place of the stream is free again. After the cancel of a file the path
    /// holds the earlier file or none, or the whole new one if the TV was done already; never a
    /// part of it (design D8). A [`Request::Open`] that was answered is not known by its
    /// request any more; its stream is closed with [`Request::Close`].
    Cancel {
        /// The request to give up, by the number it was made with.
        request: RequestId,
    },
}

/// Never prints the data, of a destination only its service, and of a command only its program:
/// a command and its input are not for the log (design D11).
impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Open { destination } => write!(
                f,
                "Open({:?}, {} bytes)",
                service_of(destination),
                destination.len()
            ),
            Self::Write { stream, data } => write!(f, "Write({stream}, {} bytes)", data.len()),
            Self::Close { stream } => write!(f, "Close({stream})"),
            Self::Command { command, limits } => write!(
                f,
                "Command({:?}, {} bytes, {limits:?})",
                program_of(command),
                command.len()
            ),
            Self::StartCommand { command } => write!(
                f,
                "StartCommand({:?}, {} bytes)",
                program_of(command),
                command.len()
            ),
            Self::CloseInput { stream } => write!(f, "CloseInput({stream})"),
            Self::WriteFile {
                path,
                mode,
                content,
            } => write!(f, "WriteFile({path:?}, {mode:#o}, {} bytes)", content.len()),
            Self::Cancel { request } => write!(f, "Cancel({request})"),
        }
    }
}

/// The answer to a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// The TV opened the stream; its number for the requests that follow.
    Opened(StreamId),
    /// The TV acknowledged all the data of the write, or the close of standard input.
    Written,
    /// The stream is closed.
    Closed,
    /// What a short command wrote, and how it ended.
    CommandOutput(CommandOutput),
    /// The TV started a long-running command.
    CommandStarted {
        /// The stream of the command, for its events and the requests that follow.
        stream: StreamId,
        /// Whether the TV has `shell_v2`: output and error text apart, an exit code, and
        /// standard input that can be closed. If not, the output is combined.
        separated: bool,
    },
    /// The TV confirmed the file.
    FileWritten,
    /// The request named by [`Request::Cancel`] was given up, or there was nothing to give up.
    Cancelled,
}

/// Something that happened on the connection without a request.
#[derive(Clone, PartialEq, Eq)]
pub enum Event {
    /// The TV sent data on a stream. No more is told on this stream until the layer says
    /// with [`Input::DataTaken`] that the caller took the data.
    Data {
        /// The stream.
        stream: StreamId,
        /// The data: the body of one `WRTE`, never empty.
        data: Bytes,
    },
    /// A stream the TV had opened is closed, and the caller did not close it with
    /// [`Request::Close`]; for a long-running command, the command has ended.
    Closed {
        /// The stream.
        stream: StreamId,
        /// `None` if the TV closed the stream; the reason the connection ended if it ended with
        /// the connection ([`Error::Closed`] after [`Input::Shutdown`]); [`Error::Cancelled`]
        /// if a [`Request::Cancel`] closed it.
        error: Option<Error>,
    },
    /// A long-running command wrote output. No more is told on this stream until the layer
    /// says with [`Input::DataTaken`] that the caller took it: once for all the output of one
    /// received body.
    Output {
        /// The stream of the command.
        stream: StreamId,
        /// Standard output or standard error; on a TV without `shell_v2` always standard output,
        /// the combined output.
        channel: Channel,
        /// The output, never empty.
        data: Bytes,
    },
    /// A long-running command exited, with its code. [`Event::Closed`] follows when the TV
    /// closes the stream. Only on a TV with `shell_v2`.
    Exit {
        /// The stream of the command.
        stream: StreamId,
        /// The exit code.
        code: u8,
    },
    /// The TV answered the liveness round trip; its time from the request to the answer
    /// (design D9).
    RoundTrip(Duration),
}

/// Never prints the data (design D11).
impl fmt::Debug for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Data { stream, data } => write!(f, "Data({stream}, {} bytes)", data.len()),
            Self::Closed { stream, error } => write!(f, "Closed({stream}, {error:?})"),
            Self::Output {
                stream,
                channel,
                data,
            } => write!(f, "Output({stream}, {channel:?}, {} bytes)", data.len()),
            Self::Exit { stream, code } => write!(f, "Exit({stream}, {code})"),
            Self::RoundTrip(time) => write!(f, "RoundTrip({time:?})"),
        }
    }
}

/// What happened, as the layer tells the machine.
pub enum Input<'a> {
    /// The bytes of one read from the connection. They are copied once, into the machine's
    /// decoder, so the layer can read into the same buffer again.
    ///
    /// Bytes are a sign of life: on an open connection they count before the silence is
    /// checked, so bytes the layer hands in late do not end the connection as idle.
    ///
    /// **A read of no bytes is ignored.** For a socket it is the end of the connection, and the
    /// layer has to say so with [`Input::ConnectionEnded`]; the machine does not take an empty
    /// read for it.
    Received(&'a [u8]),
    /// The signature of the token of [`Output::Sign`], from [`Key::sign_token`], or why it
    /// could not be made; the attempt ends with that error then.
    Signature(Result<Vec<u8>, Error>),
    /// A request of the caller.
    Request(RequestId, Request),
    /// The caller took the data of the last [`Event::Data`] of this stream, or the
    /// [`Event::Output`] of the last body: the TV may send more on it.
    ///
    /// **One `DataTaken` for one received body**, given when the caller has taken every event
    /// of the stream that one call of [`AdbMachine::handle`] returned: a body of a command can
    /// come as several [`Event::Output`] (and an [`Event::Exit`]), and the first of them is not
    /// the sign to go on. A `DataTaken` after the first event would let the TV send the next
    /// body while the rest still waits in the layer, which is what the flow control is there to
    /// prevent. Without data that waits to be taken, it does nothing.
    DataTaken(StreamId),
    /// The [`AdbMachine::deadline`] has passed, or the layer just wants the timers checked.
    Tick,
    /// The connection ended, with the error the layer saw: an error of the socket, or
    /// [`Error::ConnectionClosed`] for its end of file. On an open connection the reason is
    /// [`Error::Lost`] with this error inside; before, this error if its kind is "connection
    /// failed", and [`Error::AttemptFailed`] with it inside otherwise.
    ConnectionEnded(Error),
    /// The caller closes the connection, open or not: every stream and every request that waits
    /// ends with [`Error::Closed`], and [`Output::Close`] with it is the last output. Nothing is
    /// sent; the TV ends the streams when the layer closes the socket. The kind of the reason
    /// is [`ErrorKind::Closed`], which no owner takes for a failure.
    Shutdown,
}

/// Never prints what was received, and never a signature (design D11).
impl fmt::Debug for Input<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Received(bytes) => write!(f, "Received({} bytes)", bytes.len()),
            Self::Signature(Ok(signature)) => write!(f, "Signature({} bytes)", signature.len()),
            Self::Signature(Err(error)) => write!(f, "Signature({error:?})"),
            Self::Request(id, request) => {
                f.debug_tuple("Request").field(id).field(request).finish()
            }
            Self::DataTaken(stream) => write!(f, "DataTaken({stream})"),
            Self::Tick => f.write_str("Tick"),
            Self::ConnectionEnded(error) => f.debug_tuple("ConnectionEnded").field(error).finish(),
            Self::Shutdown => f.write_str("Shutdown"),
        }
    }
}

/// What the layer has to do, in the order returned.
#[derive(Clone, PartialEq, Eq)]
pub enum Output {
    /// Writes these bytes, one message, before the next output.
    Send {
        /// The command of the message, for the log, for example `"WRTE"`. Log this and the
        /// length, never the bytes (design D11).
        kind: &'static str,
        /// The bytes of the message: its header and its body.
        bytes: Vec<u8>,
    },
    /// Signs this token with the client's key ([`Key::sign_token`]) and gives the result back
    /// with [`Input::Signature`]. Comes at most once on a connection.
    Sign(Token),
    /// The TV opened the connection. Comes once; requests are taken from now on.
    Ready(ConnectionInfo),
    /// Something the caller has to know.
    Event(Event),
    /// The answer to a request.
    Result(RequestId, Result<Reply, Error>),
    /// Closes the connection; it has ended for this reason. Comes once, as the last output of
    /// its call; later calls answer requests with the reason and return nothing else. The kind
    /// of the reason is one a connection ends with ([`ErrorKind::ends_connection`]).
    Close(Error),
}

/// Never prints what is sent, and never a token (design D11).
impl fmt::Debug for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Send { kind, bytes } => write!(f, "Send({kind}, {} bytes)", bytes.len()),
            Self::Sign(_) => f.write_str("Sign"),
            Self::Ready(info) => f.debug_tuple("Ready").field(info).finish(),
            Self::Event(event) => f.debug_tuple("Event").field(event).finish(),
            Self::Result(id, result) => f.debug_tuple("Result").field(id).field(result).finish(),
            Self::Close(reason) => f.debug_tuple("Close").field(reason).finish(),
        }
    }
}

/// Where the connection stands. Before it is open, every phase has its deadline.
#[derive(Debug)]
enum Phase {
    /// The connection message is not sent yet.
    New,
    /// The connection message is sent; waiting for the TV's first answer.
    Connecting(Instant),
    /// The TV's token was handed out; waiting for the layer's signature.
    Signing(Instant),
    /// The signature is sent; waiting for the TV's answer to it.
    SignatureSent(Instant),
    /// The TV did not know the key and it was offered; waiting for the dialog on the TV.
    KeyOffered {
        deadline: Instant,
        /// The wait of the offer, for the error.
        wait: Duration,
        /// How often the public form was sent again for a further token.
        repeats: u8,
    },
    /// The TV opened the connection.
    Open,
    /// The connection has ended for this reason.
    Ended(Error),
}

impl Phase {
    /// The phase for a person, as [`ProtocolError::Unexpected`] tells it.
    fn name(&self) -> &'static str {
        match self {
            Self::New | Self::Connecting(_) => "waiting for the TV's first answer",
            Self::Signing(_) => "the TV's token is being signed",
            Self::SignatureSent(_) => "waiting for the answer to the signature",
            Self::KeyOffered { .. } => "waiting for the dialog on the TV",
            Self::Open => "the connection is open",
            Self::Ended(_) => "the connection has ended",
        }
    }
}

/// Who uses a stream, other than the caller once the TV opened its [`Request::Open`] (no entry
/// needed) and the liveness round trip (known to [`Liveness`]).
enum User {
    /// The caller's [`Request::Open`]; the TV did not answer yet.
    Opening(RequestId),
    /// A short command; the core reads its stream (design D7).
    Collect(RequestId, Collect),
    /// A long-running command (design D7).
    Command {
        /// The request that started it: it waits until the TV started the command, and names
        /// the command for [`Request::Cancel`] after that.
        request: RequestId,
        /// Whether the TV started the command and the request was answered.
        started: bool,
        running: Running,
    },
    /// A file being written; the core reads its stream (design D8).
    File(RequestId, FileWrite),
}

/// Shows the request and sizes, never a command's output or a file's content (design D11).
impl fmt::Debug for User {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Opening(id) => write!(f, "Opening({id})"),
            Self::Collect(id, collect) => write!(
                f,
                "Collect({id}, {} bytes of output)",
                collect.output.stdout.len() + collect.output.stderr.len()
            ),
            Self::Command {
                request, started, ..
            } => write!(f, "Command({request}, started: {started})"),
            Self::File(id, file) => write!(f, "File({id}, {} bytes)", file.size),
        }
    }
}

impl User {
    /// Whether the core reads and closes the stream itself, so the caller has no say on it.
    fn is_internal(&self) -> bool {
        matches!(self, Self::Collect(..) | Self::File(..))
    }

    /// When the core gives up on the stream.
    fn deadline(&self) -> Option<Instant> {
        match self {
            Self::Collect(_, collect) => Some(collect.deadline),
            Self::File(_, file) => Some(file.deadline),
            Self::Opening(_) | Self::Command { .. } => None,
        }
    }

    /// The request the stream was opened for.
    fn request(&self) -> RequestId {
        match self {
            Self::Opening(id)
            | Self::Collect(id, _)
            | Self::File(id, _)
            | Self::Command { request: id, .. } => *id,
        }
    }

    /// The request that waits for the stream's answer, if one does.
    fn waiting(&self) -> Option<RequestId> {
        match self {
            Self::Command { started: true, .. } => None,
            _ => Some(self.request()),
        }
    }
}

/// The state machine of one connection to a TV's ADB service.
pub struct AdbMachine {
    options: Options,
    phase: Phase,
    decoder: Decoder,
    /// The largest body the machine sends: the least a TV takes until the TV's `CNXN`, then the
    /// largest body of the connection.
    max_body: usize,
    /// Whether a sent body carries its checksum: until the TV's version is known, and for a TV
    /// that requires it.
    checksum: bool,
    /// When bytes arrived last; before the first, when the machine was created.
    last_received: Instant,
    /// The TV's answer, once the connection is open.
    info: Option<ConnectionInfo>,
    streams: Streams,
    /// The users of streams that are not the caller's open streams.
    users: Vec<(StreamId, User)>,
    liveness: Liveness,
}

/// Shows where the connection stands, and nothing that was received or waits to be sent (design
/// D11).
impl fmt::Debug for AdbMachine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AdbMachine")
            .field("phase", &self.phase)
            .field("max_body", &self.max_body)
            .field("checksum", &self.checksum)
            .field("streams", &self.streams)
            .field("users", &self.users.len())
            .finish_non_exhaustive()
    }
}

impl AdbMachine {
    /// A machine for a connection that was made at `now`.
    #[must_use]
    pub fn new(options: Options, now: Instant) -> Self {
        Self {
            options,
            phase: Phase::New,
            decoder: Decoder::new(MAX_BODY),
            max_body: MIN_PEER_BODY,
            checksum: true,
            last_received: now,
            info: None,
            streams: Streams::new(MIN_PEER_BODY),
            users: Vec::new(),
            liveness: Liveness::new(),
        }
    }

    /// Handles one input at `now` and returns what to do, in order.
    ///
    /// The first call sends the connection message, and the limit for the TV's first answer
    /// counts from it. Timers are checked first, with every input: a deadline that has passed
    /// acts before the input. The one exception is the silence of an open connection: received
    /// bytes count before it is checked, so bytes the layer hands in late are a sign of life and
    /// not the end. When the connection ends in the call, [`Output::Close`] is its last output.
    /// After it every request is answered with the reason and everything else is ignored.
    pub fn handle(&mut self, input: Input<'_>, now: Instant) -> Vec<Output> {
        let mut out = Vec::new();
        if let Phase::Ended(reason) = &self.phase {
            if let Input::Request(id, _) = input {
                out.push(Output::Result(id, Err(reason.clone())));
            }
            return out;
        }
        self.step(input, now, &mut out);
        // In one place, so nothing can follow it.
        if let Phase::Ended(reason) = &self.phase {
            out.push(Output::Close(reason.clone()));
        }
        out
    }

    /// One input on a connection that has not ended.
    fn step(&mut self, input: Input<'_>, now: Instant, out: &mut Vec<Output>) {
        if matches!(input, Input::Shutdown) {
            debug!("the caller closes the connection");
            return self.end(Error::Closed, out);
        }
        if matches!(self.phase, Phase::New) {
            self.phase = Phase::Connecting(now + ANSWER_TIMEOUT);
            let description = SystemDescription::client().encode();
            let hello = Message::new(Command::Cnxn, VERSION, ANNOUNCED_BODY, description);
            self.send(hello, out);
        }
        // Bytes are proof of life, however late the layer hands them in: they count before the
        // silence is checked. The other limits of an open connection act first all the same.
        if self.is_open() && matches!(&input, Input::Received(bytes) if !bytes.is_empty()) {
            self.last_received = now;
        }
        self.expire(now, out);
        if let Phase::Ended(reason) = &self.phase {
            if let Input::Request(id, _) = input {
                out.push(Output::Result(id, Err(reason.clone())));
            }
            return;
        }
        match input {
            Input::Received(bytes) => self.on_received(bytes, now, out),
            Input::Signature(result) => self.on_signature(result, now, out),
            Input::Request(id, request) => self.on_request(id, request, now, out),
            Input::DataTaken(stream) => {
                // The core takes the data of its own streams.
                if !self.is_internal(stream) {
                    self.taken(stream, now, out);
                }
            }
            Input::Tick | Input::Shutdown => {}
            Input::ConnectionEnded(error) => {
                let reason = match self.phase {
                    Phase::Open => Error::Lost(Box::new(error)),
                    _ => failed_attempt(error),
                };
                self.end(reason, out);
            }
        }
    }

    /// When the machine wants the next [`Input::Tick`]: the earliest of its limits. `None` if
    /// nothing is awaited, or the connection has ended. An open connection always has one: the
    /// round trip of liveness, or its silence limit.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        match self.phase {
            // The connection message is due.
            Phase::New => Some(self.last_received),
            Phase::Connecting(deadline)
            | Phase::Signing(deadline)
            | Phase::SignatureSent(deadline)
            | Phase::KeyOffered { deadline, .. } => Some(deadline),
            Phase::Open => {
                let users = self.users.iter().filter_map(|(_, user)| user.deadline());
                let liveness = self.liveness.deadline(self.last_received);
                users.chain(self.streams.deadline()).chain([liveness]).min()
            }
            Phase::Ended(_) => None,
        }
    }

    /// When bytes of the TV arrived last; before the first, when the machine was created.
    #[must_use]
    pub fn last_received(&self) -> Instant {
        self.last_received
    }

    /// The TV's answer to the connection message, once the connection is open.
    #[must_use]
    pub fn info(&self) -> Option<&ConnectionInfo> {
        self.info.as_ref()
    }

    /// Whether the TV opened the connection and it has not ended.
    #[must_use]
    pub fn is_open(&self) -> bool {
        matches!(self.phase, Phase::Open)
    }

    /// Whether the connection has ended.
    #[must_use]
    pub fn has_ended(&self) -> bool {
        matches!(self.phase, Phase::Ended(_))
    }

    /// Whether the TV has `shell_v2`.
    fn separated(&self) -> bool {
        self.info
            .as_ref()
            .is_some_and(|info| info.description.has_feature(SHELL_V2))
    }

    /// Acts on every deadline that has passed.
    fn expire(&mut self, now: Instant, out: &mut Vec<Output>) {
        let reason = match self.phase {
            Phase::Connecting(deadline) if now >= deadline => {
                Error::Timeout(ANSWER_TIMEOUT, "waiting for the TV's first answer")
            }
            Phase::Signing(deadline) if now >= deadline => {
                Error::Timeout(ANSWER_TIMEOUT, "signing the TV's token")
            }
            Phase::SignatureSent(deadline) if now >= deadline => {
                Error::Timeout(ANSWER_TIMEOUT, "waiting for the answer to the signature")
            }
            Phase::KeyOffered { deadline, wait, .. } if now >= deadline => {
                Error::NotConfirmed(wait)
            }
            Phase::Open if now >= Liveness::idle_deadline(self.last_received) => {
                Error::Idle(IDLE_LIMIT)
            }
            Phase::Open => return self.expire_open(now, out),
            _ => return,
        };
        self.end(reason, out);
    }

    /// The deadlines of an open connection: opening streams, commands and files, the round
    /// trip.
    fn expire_open(&mut self, now: Instant, out: &mut Vec<Output>) {
        let mut events = Vec::new();
        self.streams.expire(now, &mut events);
        self.flush(Vec::new(), events, now, out);
        while let Some(index) = self
            .users
            .iter()
            .position(|(_, user)| user.deadline().is_some_and(|deadline| now >= deadline))
        {
            if self.has_ended() {
                return;
            }
            let (stream, user) = self.users.swap_remove(index);
            self.close_stream(stream, out);
            let error = match user {
                User::Collect(id, collect) => {
                    debug!(%stream, time = ?collect.time, "a command did not end in time; closed");
                    (id, Error::NoAnswer(collect.time, "a command"))
                }
                User::File(id, file) => {
                    debug!(%stream, size = file.size, "a file was not confirmed in time; closed");
                    (id, Error::NoAnswer(FILE_TIME, "writing a file"))
                }
                User::Opening(_) | User::Command { .. } => continue,
            };
            out.push(Output::Result(error.0, Err(error.1)));
        }
        if self.has_ended() {
            return;
        }
        if self
            .liveness
            .round_trip_due(self.last_received)
            .is_some_and(|due| now >= due)
        {
            self.send_round_trip(now, out);
        }
    }

    /// Opens the round trip's stream, in the slot kept for it.
    fn send_round_trip(&mut self, now: Instant, out: &mut Vec<Output>) {
        let mut messages = Vec::new();
        match self
            .streams
            .open_reserved(ROUND_TRIP_DESTINATION, now, &mut messages)
        {
            Ok(stream) => {
                trace!(%stream, "a round trip after silence");
                self.liveness.sent(Some(stream), now);
            }
            Err(error) => {
                debug!(%error, "no round trip");
                self.liveness.sent(None, now);
            }
        }
        self.flush(messages, Vec::new(), now, out);
    }

    /// The round trip on `stream` was answered at `now`, or given up.
    fn round_trip_answered(
        &mut self,
        stream: StreamId,
        now: Option<Instant>,
        out: &mut Vec<Output>,
    ) {
        match self.liveness.answered(stream, now) {
            Some(time) => {
                debug!(?time, "round trip");
                out.push(Output::Event(Event::RoundTrip(time)));
            }
            None => debug!(%stream, "the round trip was not answered"),
        }
    }

    /// Ends the connection: every stream and every waiting request ends with the reason.
    /// [`AdbMachine::handle`] adds [`Output::Close`] as the last output of the call.
    ///
    /// `reason` has a kind a connection ends with (design D10): an error of another kind, which
    /// tells of a single request, is wrapped by the one who ends ([`AdbMachine::fail`]).
    fn end(&mut self, reason: Error, out: &mut Vec<Output>) {
        if self.has_ended() {
            return;
        }
        debug_assert!(
            reason.kind().ends_connection(),
            "the end of a connection with the kind of a request: {reason:?}"
        );
        debug!(kind = ?reason.kind(), %reason, "the connection ended");
        for ended in self.streams.end() {
            if self.liveness.is_round_trip(ended.stream) {
                self.liveness.answered(ended.stream, None);
                continue;
            }
            let user = self.take_user(ended.stream);
            if let Some(id) = user.as_ref().and_then(User::waiting) {
                out.push(Output::Result(id, Err(reason.clone())));
            }
            // The writes of the core's own streams are not the caller's.
            if user.as_ref().is_some_and(User::is_internal) {
                continue;
            }
            for id in ended.unfinished {
                out.push(Output::Result(id, Err(reason.clone())));
            }
            let started = user.as_ref().is_none_or(|user| user.waiting().is_none());
            if ended.open && started {
                out.push(Output::Event(Event::Closed {
                    stream: ended.stream,
                    error: Some(reason.clone()),
                }));
            }
        }
        self.users.clear();
        self.phase = Phase::Ended(reason);
    }

    /// Ends the connection for a reason of the client itself, which has the kind of a single
    /// request: a signature that cannot be made, a message that cannot be encoded. The reason
    /// of the end carries it, with a kind a connection ends with (design D10): a lost
    /// connection if it was open, a failed attempt if not.
    fn fail(&mut self, cause: Error, out: &mut Vec<Output>) {
        let reason = match self.phase {
            Phase::Open => Error::Lost(Box::new(cause)),
            _ => failed_attempt(cause),
        };
        self.end(reason, out);
    }

    /// Adds the write of `message` to the outputs. Nothing is sent once the connection has
    /// ended.
    fn send(&mut self, message: Message, out: &mut Vec<Output>) {
        if self.has_ended() {
            return;
        }
        match message.encode(self.max_body, self.checksum) {
            Ok(bytes) => {
                trace!(
                    command = %message.command,
                    arg0 = message.arg0,
                    arg1 = message.arg1,
                    len = message.body.len(),
                    "sent"
                );
                out.push(Output::Send {
                    kind: message.command.name(),
                    bytes,
                });
            }
            // A body the TV does not take. The streams never make one, and the connection's own
            // messages are short; only a signature of the layer can be too long.
            Err(error) => self.fail(error, out),
        }
    }

    /// Sends the messages of the streams and tells what happened to them.
    fn flush(
        &mut self,
        messages: Vec<Message>,
        events: Vec<StreamEvent>,
        now: Instant,
        out: &mut Vec<Output>,
    ) {
        for message in messages {
            self.send(message, out);
        }
        for event in events {
            if self.has_ended() {
                return;
            }
            self.on_stream_event(event, now, out);
        }
    }

    /// Closes `stream` for the core and returns the writes the TV did not acknowledge in full.
    fn close_stream(&mut self, stream: StreamId, out: &mut Vec<Output>) -> Vec<WriteTag> {
        let mut messages = Vec::new();
        let unfinished = self.streams.close(stream, &mut messages);
        for message in messages {
            self.send(message, out);
        }
        unfinished.unwrap_or_default()
    }

    /// The data of `stream` was taken: the TV may send more, and what it sent already follows.
    fn taken(&mut self, stream: StreamId, now: Instant, out: &mut Vec<Output>) {
        let (mut messages, mut events) = (Vec::new(), Vec::new());
        self.streams.data_taken(stream, &mut messages, &mut events);
        self.flush(messages, events, now, out);
    }

    fn on_received(&mut self, bytes: &[u8], now: Instant, out: &mut Vec<Output>) {
        if bytes.is_empty() {
            return;
        }
        self.last_received = now;
        self.decoder.push(bytes);
        while !self.has_ended() {
            match self.decoder.next_message() {
                Ok(Some(message)) => self.on_message(message, now, out),
                Ok(None) => return,
                Err(error) => self.end(error, out),
            }
        }
    }

    /// One complete message of the TV.
    fn on_message(&mut self, message: Message, now: Instant, out: &mut Vec<Output>) {
        trace!(
            command = %message.command,
            arg0 = message.arg0,
            arg1 = message.arg1,
            len = message.body.len(),
            "received"
        );
        let open = self.is_open();
        match message.command {
            Command::Open | Command::Okay | Command::Wrte | Command::Clse if open => {
                let (mut messages, mut events) = (Vec::new(), Vec::new());
                match self.streams.on_message(message, &mut messages, &mut events) {
                    Ok(()) => self.flush(messages, events, now, out),
                    Err(error) => self.end(error.into(), out),
                }
            }
            Command::Stls if !open => {
                debug!("the TV asks for TLS");
                self.end(Error::TlsRequired, out);
            }
            Command::Cnxn if !open => self.on_connected(&message, out),
            Command::Auth if !open => self.on_auth(&message, now, out),
            command => self.unexpected(command, out),
        }
    }

    /// A message that cannot come in this phase ends the connection.
    fn unexpected(&mut self, command: Command, out: &mut Vec<Output>) {
        let state = self.phase.name();
        self.end(ProtocolError::Unexpected { command, state }.into(), out);
    }

    /// The TV's `CNXN`: the connection is open.
    fn on_connected(&mut self, message: &Message, out: &mut Vec<Output>) {
        let authorisation = match self.phase {
            Phase::Connecting(_) => Authorisation::NotAsked,
            Phase::SignatureSent(_) => Authorisation::KnownKey,
            Phase::KeyOffered { .. } => Authorisation::KeyConfirmed,
            // The TV asked for a signature and did not wait for it.
            _ => return self.unexpected(Command::Cnxn, out),
        };
        let max_body = match connection_max_body(message.arg1) {
            Ok(max_body) => max_body,
            Err(error) => return self.end(error, out),
        };
        let version = message.arg0;
        self.decoder.set_version(version);
        self.decoder.set_max_body(max_body);
        self.checksum = checksum_required(version);
        self.max_body = max_body;
        self.streams = Streams::new(max_body);
        let info = ConnectionInfo {
            version,
            max_body,
            description: SystemDescription::parse(&message.body),
            authorisation,
        };
        debug!(
            version = format_args!("{version:#010x}"),
            max_body,
            ?authorisation,
            model = ?info.description.model,
            features = ?info.description.features,
            "the connection is open"
        );
        self.phase = Phase::Open;
        self.info = Some(info.clone());
        out.push(Output::Ready(info));
    }

    /// The TV's `AUTH`: a token to sign, or the sign that it does not know the key.
    fn on_auth(&mut self, message: &Message, now: Instant, out: &mut Vec<Output>) {
        if message.arg0 != AUTH_TOKEN {
            return self.unexpected(Command::Auth, out);
        }
        let Ok(token) = Token::try_from(&message.body[..]) else {
            let len = message.body.len();
            return self.end(ProtocolError::TokenLength { len }.into(), out);
        };
        match self.phase {
            Phase::Connecting(_) => {
                debug!("the TV asks for authorisation");
                self.phase = Phase::Signing(now + ANSWER_TIMEOUT);
                out.push(Output::Sign(token));
            }
            Phase::SignatureSent(_) => match &self.options.offer {
                Some(offer) => {
                    debug!(wait = ?offer.wait, "the TV does not know the key; it is offered");
                    let body = offer.body();
                    self.phase = Phase::KeyOffered {
                        // The wait is at most `MAX_OFFER_WAIT` (`KeyOffer::new`).
                        deadline: now + offer.wait,
                        wait: offer.wait,
                        repeats: 0,
                    };
                    self.send(Message::new(Command::Auth, AUTH_PUBLIC_KEY, 0, body), out);
                }
                None => {
                    debug!("the TV does not know the key; it is not offered");
                    self.end(Error::NotAuthorised, out);
                }
            },
            // The daemon of Android 10 and older asks again when the part of the TV that shows
            // the dialog was not ready for the offer; it shows the dialog for the answer to this
            // token. A token is never signed a second time: the answer is the public form again,
            // as AOSP's client gives it. The wait for the dialog goes on unchanged.
            Phase::KeyOffered { repeats, .. } if repeats < KEY_OFFER_REPEATS => {
                if let Phase::KeyOffered { repeats, .. } = &mut self.phase {
                    *repeats += 1;
                }
                debug!(
                    repeats = repeats + 1,
                    "a further token while the dialog is awaited; the key is offered again"
                );
                if let Some(body) = self.options.offer.as_ref().map(KeyOffer::body) {
                    self.send(Message::new(Command::Auth, AUTH_PUBLIC_KEY, 0, body), out);
                }
            }
            // A TV that keeps asking gets no more answers: the offer's wait ends the attempt.
            Phase::KeyOffered { .. } => {
                debug!("a further token after the key was offered again, ignored");
            }
            _ => self.unexpected(Command::Auth, out),
        }
    }

    /// The layer's signature of the token.
    fn on_signature(
        &mut self,
        result: Result<Vec<u8>, Error>,
        now: Instant,
        out: &mut Vec<Output>,
    ) {
        if !matches!(self.phase, Phase::Signing(_)) {
            debug!("a signature that was not asked for, ignored");
            return;
        }
        match result {
            Ok(signature) => {
                self.phase = Phase::SignatureSent(now + ANSWER_TIMEOUT);
                self.send(
                    Message::new(Command::Auth, AUTH_SIGNATURE, 0, signature),
                    out,
                );
            }
            // The key's error is that of a request; the attempt ends as a failed connection
            // that carries it.
            Err(error) => self.fail(error, out),
        }
    }

    fn on_request(&mut self, id: RequestId, request: Request, now: Instant, out: &mut Vec<Output>) {
        if !self.is_open() {
            out.push(Output::Result(id, Err(Error::NotReady)));
            return;
        }
        let (mut messages, mut events) = (Vec::new(), Vec::new());
        let mut results = Vec::new();
        match request {
            Request::Cancel { request } => return self.on_cancel(id, request, out),
            Request::Open { destination } => {
                match self.streams.open(&destination, now, &mut messages) {
                    Ok(stream) => self.users.push((stream, User::Opening(id))),
                    Err(error) => results.push((id, Err(error))),
                }
            }
            Request::Write { stream, data } => {
                let data = match self.user(stream) {
                    None if !self.liveness.is_round_trip(stream) => Ok(data),
                    Some(User::Command {
                        started: true,
                        running,
                        ..
                    }) => Ok(running.reader.stdin(&data, self.max_body)),
                    _ => Err(Error::StreamClosed),
                };
                let written = data.and_then(|data| {
                    self.streams
                        .write(stream, id, data, &mut messages, &mut events)
                });
                if let Err(error) = written {
                    results.push((id, Err(error)));
                }
            }
            Request::CloseInput { stream } => {
                let packet = match self.user(stream) {
                    Some(User::Command {
                        started: true,
                        running,
                        ..
                    }) if running.reader.separated() => Ok(stdin_packets(&[], 1, true)),
                    Some(User::Command { started: true, .. }) => Err(Error::NotSupported(
                        "closing standard input on a TV without shell_v2",
                    )),
                    // A stream of `Request::Open` carries the caller's bytes as they are.
                    None if self.streams.is_open(stream)
                        && !self.liveness.is_round_trip(stream) =>
                    {
                        Err(Error::NotSupported(
                            "closing standard input on a stream that is not a command",
                        ))
                    }
                    _ => Err(Error::StreamClosed),
                };
                let written = packet.and_then(|packet| {
                    self.streams
                        .write(stream, id, packet, &mut messages, &mut events)
                });
                if let Err(error) = written {
                    results.push((id, Err(error)));
                }
            }
            Request::Close { stream } => {
                // The core's own streams are not the caller's to close.
                if !self.is_internal(stream) {
                    if let Some(waiting) = self.take_user(stream).as_ref().and_then(User::waiting) {
                        results.push((waiting, Err(Error::StreamClosed)));
                    }
                    let unfinished = self.streams.close(stream, &mut messages);
                    for write in unfinished.unwrap_or_default() {
                        results.push((write, Err(Error::StreamClosed)));
                    }
                }
                results.push((id, Ok(Reply::Closed)));
            }
            Request::Command { command, limits } => {
                let separated = self.separated();
                let checked = check_command(&command).and_then(|()| check_limits(&limits));
                let opened = checked.and_then(|()| {
                    let destination = destination(&command, separated);
                    self.streams.open(&destination, now, &mut messages)
                });
                match opened {
                    Ok(stream) => {
                        debug!(%stream, program = program_of(&command), separated, "a command");
                        let collect = Collect::new(separated, limits, now);
                        self.users.push((stream, User::Collect(id, collect)));
                    }
                    Err(error) => results.push((id, Err(error))),
                }
            }
            Request::StartCommand { command } => {
                let separated = self.separated();
                let opened = check_command(&command).and_then(|()| {
                    let destination = destination(&command, separated);
                    self.streams.open(&destination, now, &mut messages)
                });
                match opened {
                    Ok(stream) => {
                        debug!(
                            %stream,
                            program = program_of(&command),
                            separated,
                            "a long-running command"
                        );
                        let running = Running {
                            reader: Reader::new(separated),
                            started: now,
                        };
                        let user = User::Command {
                            request: id,
                            started: false,
                            running,
                        };
                        self.users.push((stream, user));
                    }
                    Err(error) => results.push((id, Err(error))),
                }
            }
            Request::WriteFile {
                path,
                mode,
                content,
            } => {
                let size = content.len();
                let opened = if self.separated() {
                    check_file(&path, mode, size).and_then(|()| {
                        let destination = destination(&command_line(&path, mode, size), true);
                        self.streams.open(&destination, now, &mut messages)
                    })
                } else {
                    Err(Error::NotSupported(
                        "writing a file on a TV without shell_v2",
                    ))
                };
                match opened {
                    Ok(stream) => {
                        debug!(%stream, path, mode = format_args!("{mode:o}"), size, "writing a file");
                        let input =
                            stdin_packets(&content, self.max_body - PACKET_HEADER_LEN, true);
                        let file = FileWrite {
                            input: Some(input),
                            reader: Reader::new(true),
                            output: 0,
                            deadline: now + FILE_TIME,
                            started: now,
                            size,
                        };
                        self.users.push((stream, User::File(id, file)));
                    }
                    Err(error) => results.push((id, Err(error))),
                }
            }
        }
        self.flush(messages, events, now, out);
        self.answer(results, out);
    }

    /// Adds the results of the requests a call collected. Should the connection have ended
    /// while the request was handled, each of them gets the reason instead: no request is left
    /// without an answer, and none is told of a success on a connection that is gone.
    ///
    /// The connection cannot end there today: only a message that cannot be encoded ends it
    /// outside the handling of received bytes, the streams make none (see
    /// [`AdbMachine::send`]), and a request that sends a message with a body collects no
    /// result. The rule holds all the same if that changes.
    fn answer(&self, results: Vec<(RequestId, Result<Reply, Error>)>, out: &mut Vec<Output>) {
        let ended = match &self.phase {
            Phase::Ended(reason) => Some(reason),
            _ => None,
        };
        out.extend(results.into_iter().map(|(id, result)| {
            let result = match ended {
                Some(reason) => Err(reason.clone()),
                None => result,
            };
            Output::Result(id, result)
        }));
    }

    /// [`Request::Cancel`]: gives up `request`, and answers the cancel `id`.
    fn on_cancel(&mut self, id: RequestId, request: RequestId, out: &mut Vec<Output>) {
        // The request a stream was opened for, or a write of the caller on one of its streams.
        // The core's own writes are on streams the first search finds by their request.
        let by_request = self
            .users
            .iter()
            .find(|(_, user)| user.request() == request)
            .map(|(stream, _)| *stream);
        let stream = by_request.or_else(|| {
            self.streams
                .writing(request)
                .find(|stream| !self.is_internal(*stream))
        });
        if let Some(stream) = stream {
            let user = self.take_user(stream);
            let open = self.streams.is_open(stream);
            let unfinished = self.close_stream(stream, out);
            debug!(%stream, request, open, "a request was cancelled; its stream is closed");
            let waiting = user.as_ref().and_then(User::waiting);
            if let Some(waiting) = waiting {
                out.push(Output::Result(waiting, Err(Error::Cancelled)));
            }
            // The writes of the core's own streams are not the caller's.
            if !user.as_ref().is_some_and(User::is_internal) {
                for write in unfinished {
                    let error = if write == request {
                        Error::Cancelled
                    } else {
                        Error::StreamClosed
                    };
                    out.push(Output::Result(write, Err(error)));
                }
            }
            // The caller knows the stream: it is told that it is gone.
            if open && waiting.is_none() {
                out.push(Output::Event(Event::Closed {
                    stream,
                    error: Some(Error::Cancelled),
                }));
            }
        } else {
            debug!(request, "nothing to cancel");
        }
        out.push(Output::Result(id, Ok(Reply::Cancelled)));
    }

    /// What happened to a stream, told to the one who uses it.
    fn on_stream_event(&mut self, event: StreamEvent, now: Instant, out: &mut Vec<Output>) {
        match event {
            StreamEvent::Opened(stream) => self.on_opened(stream, now, out),
            StreamEvent::OpenFailed(stream, error) => {
                if self.liveness.is_round_trip(stream) {
                    // `CLSE` is the answer the round trip waits for; none gives it up.
                    let answered = (error == Error::StreamRefused).then_some(now);
                    return self.round_trip_answered(stream, answered, out);
                }
                match self.take_user(stream).as_ref().and_then(User::waiting) {
                    Some(id) => out.push(Output::Result(id, Err(error))),
                    None => debug!(%stream, "a stream nobody waits for was not opened"),
                }
            }
            StreamEvent::Data(stream, data) => self.on_data(stream, data, now, out),
            StreamEvent::Written(stream, tag) => match self.user(stream) {
                // The content of a file, or the end of a short command's standard input.
                Some(user) if user.is_internal() => trace!(%stream, "the TV took the core's write"),
                _ => out.push(Output::Result(tag, Ok(Reply::Written))),
            },
            // The core takes the data of its own streams at once: these writes are the caller's.
            StreamEvent::Unfinished(_, writes) => {
                for id in writes {
                    out.push(Output::Result(id, Err(Error::StreamClosed)));
                }
            }
            StreamEvent::Closed { stream, unfinished } => {
                self.on_closed(stream, unfinished, now, out);
            }
        }
    }

    /// The TV opened a stream.
    fn on_opened(&mut self, stream: StreamId, now: Instant, out: &mut Vec<Output>) {
        if self.liveness.is_round_trip(stream) {
            // A TV that has the destination answers all the same; the stream is not needed.
            self.close_stream(stream, out);
            return self.round_trip_answered(stream, Some(now), out);
        }
        match self.user_mut(stream) {
            None => debug!(%stream, "a stream nobody asked for is open"),
            Some(User::Opening(_)) => {
                if let Some(User::Opening(id)) = self.take_user(stream) {
                    out.push(Output::Result(id, Ok(Reply::Opened(stream))));
                }
            }
            Some(User::Command {
                request,
                started,
                running,
            }) => {
                if !*started {
                    *started = true;
                    let separated = running.reader.separated();
                    let reply = Reply::CommandStarted { stream, separated };
                    out.push(Output::Result(*request, Ok(reply)));
                }
            }
            Some(User::File(_, file)) => {
                if let Some(input) = file.input.take() {
                    let (mut messages, mut events) = (Vec::new(), Vec::new());
                    let written =
                        self.streams
                            .write(stream, CORE_WRITE, input, &mut messages, &mut events);
                    self.flush(messages, events, now, out);
                    if let Err(error) = written {
                        self.finish_file(stream, Err(error), now, out);
                    }
                }
            }
            Some(User::Collect(_, collect)) => {
                // A short command gets no standard input: it reads the end. Without `shell_v2`
                // there is no way to say so.
                if collect.reader.separated() {
                    let (mut messages, mut events) = (Vec::new(), Vec::new());
                    let end = stdin_packets(&[], 1, true);
                    let written =
                        self.streams
                            .write(stream, CORE_WRITE, end, &mut messages, &mut events);
                    self.flush(messages, events, now, out);
                    if let Err(error) = written {
                        debug!(%stream, %error, "the end of standard input was not sent");
                    }
                }
            }
        }
    }

    /// The TV sent data on a stream.
    fn on_data(&mut self, stream: StreamId, data: Bytes, now: Instant, out: &mut Vec<Output>) {
        let Some(user) = self.user_mut(stream) else {
            out.push(Output::Event(Event::Data { stream, data }));
            return;
        };
        match user {
            User::Opening(_) => out.push(Output::Event(Event::Data { stream, data })),
            User::Command { running, .. } => {
                let pieces = match running.reader.read(data) {
                    Ok(pieces) => pieces,
                    Err(error) => return self.bad_packet(stream, error, out),
                };
                let mut output = false;
                for piece in pieces {
                    match piece {
                        Piece::Output(channel, data) => {
                            output = true;
                            out.push(Output::Event(Event::Output {
                                stream,
                                channel,
                                data,
                            }));
                        }
                        Piece::Exit(code) => {
                            let time = now.saturating_duration_since(running.started);
                            debug!(%stream, code, ?time, "a long-running command exited");
                            out.push(Output::Event(Event::Exit { stream, code }));
                        }
                    }
                }
                // A body without output is the core's to acknowledge.
                if !output {
                    self.taken(stream, now, out);
                }
            }
            User::Collect(_, collect) => {
                let progress = match collect.reader.read(data) {
                    Ok(pieces) => collect.take(pieces),
                    Err(error) => return self.bad_packet(stream, error, out),
                };
                match progress {
                    Progress::Running => self.taken(stream, now, out),
                    Progress::Done => self.finish_command(stream, now, out),
                }
            }
            User::File(_, file) => {
                let pieces = match file.reader.read(data) {
                    Ok(pieces) => pieces,
                    Err(error) => return self.bad_packet(stream, error, out),
                };
                let mut exit = None;
                for piece in pieces {
                    match piece {
                        Piece::Output(_, data) => file.output += data.len(),
                        Piece::Exit(code) => {
                            exit = Some(code);
                            break;
                        }
                    }
                }
                match exit {
                    None => self.taken(stream, now, out),
                    Some(0) => self.finish_file(stream, Ok(Reply::FileWritten), now, out),
                    Some(code) => {
                        let error = Error::FileNotWritten {
                            exit_code: Some(code),
                        };
                        self.finish_file(stream, Err(error), now, out);
                    }
                }
            }
        }
    }

    /// The TV closed a stream it had opened.
    fn on_closed(
        &mut self,
        stream: StreamId,
        unfinished: Vec<WriteTag>,
        now: Instant,
        out: &mut Vec<Output>,
    ) {
        match self.take_user(stream) {
            Some(User::Collect(id, collect)) => {
                // The end of a command on a TV without `shell_v2`.
                log_command(
                    stream,
                    &collect,
                    now,
                    "the TV closed the stream of a command",
                );
                out.push(Output::Result(id, Ok(Reply::CommandOutput(collect.output))));
            }
            Some(User::File(id, file)) => {
                debug!(%stream, size = file.size, "the TV closed the stream of a file without an exit code");
                let error = Error::FileNotWritten { exit_code: None };
                out.push(Output::Result(id, Err(error)));
            }
            user => {
                if let Some(User::Command { running, .. }) = user {
                    let time = now.saturating_duration_since(running.started);
                    debug!(%stream, ?time, "a long-running command ended");
                }
                for id in unfinished {
                    out.push(Output::Result(id, Err(Error::StreamClosed)));
                }
                out.push(Output::Event(Event::Closed {
                    stream,
                    error: None,
                }));
            }
        }
    }

    /// A short command is done: it exited, or its output reached the limit.
    fn finish_command(&mut self, stream: StreamId, now: Instant, out: &mut Vec<Output>) {
        if let Some(User::Collect(id, collect)) = self.take_user(stream) {
            self.close_stream(stream, out);
            log_command(stream, &collect, now, "a command ended");
            out.push(Output::Result(id, Ok(Reply::CommandOutput(collect.output))));
        }
    }

    /// A file write is done, with the TV's confirmation or without it.
    fn finish_file(
        &mut self,
        stream: StreamId,
        result: Result<Reply, Error>,
        now: Instant,
        out: &mut Vec<Output>,
    ) {
        if let Some(User::File(id, file)) = self.take_user(stream) {
            self.close_stream(stream, out);
            debug!(
                %stream,
                size = file.size,
                output = file.output,
                time = ?now.saturating_duration_since(file.started),
                written = result.is_ok(),
                "a file write ended"
            );
            out.push(Output::Result(id, result));
        }
    }

    /// The TV broke the packets of `shell_v2` on a stream: the connection ends.
    fn bad_packet(&mut self, stream: StreamId, error: PacketError, out: &mut Vec<Output>) {
        let stream = stream.number();
        let error = match error {
            PacketError::EmptyExit => ProtocolError::EmptyExit { stream },
        };
        self.end(error.into(), out);
    }

    /// Whether the core reads and closes `stream` itself.
    fn is_internal(&self, stream: StreamId) -> bool {
        self.liveness.is_round_trip(stream) || self.user(stream).is_some_and(User::is_internal)
    }

    fn user(&self, stream: StreamId) -> Option<&User> {
        self.users
            .iter()
            .find(|(s, _)| *s == stream)
            .map(|(_, user)| user)
    }

    fn user_mut(&mut self, stream: StreamId) -> Option<&mut User> {
        self.users
            .iter_mut()
            .find(|(s, _)| *s == stream)
            .map(|(_, user)| user)
    }

    /// The user of `stream`, taken from the list.
    fn take_user(&mut self, stream: StreamId) -> Option<User> {
        let index = self.users.iter().position(|(s, _)| *s == stream)?;
        Some(self.users.swap_remove(index).1)
    }
}

/// The reason an attempt ends with, for the error that ended it before the connection was open:
/// the error itself if its kind is "connection failed", and wrapped as a failed attempt
/// otherwise, so no attempt ends with another kind than those of design D10.
fn failed_attempt(error: Error) -> Error {
    match error.kind() {
        ErrorKind::ConnectionFailed => error,
        _ => Error::AttemptFailed(Box::new(error)),
    }
}

/// The end of a short command for the log: sizes, exit code and time, never the output (design
/// D11).
fn log_command(stream: StreamId, collect: &Collect, now: Instant, what: &str) {
    debug!(
        %stream,
        stdout = collect.output.stdout.len(),
        stderr = collect.output.stderr.len(),
        exit_code = ?collect.output.exit_code,
        cut = collect.output.cut,
        time = ?now.saturating_duration_since(collect.started),
        "{what}"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A connection a TV with `shell_v2` opened without authorisation.
    fn open() -> (AdbMachine, Instant) {
        let now = Instant::now();
        let mut machine = AdbMachine::new(Options::default(), now);
        machine.handle(Input::Tick, now);
        let hello = Message::new(
            Command::Cnxn,
            VERSION,
            4096,
            &b"device::features=shell_v2"[..],
        )
        .encode(MAX_BODY, false)
        .expect("encodes");
        let out = machine.handle(Input::Received(&hello), now);
        assert!(matches!(out[..], [Output::Ready(_)]), "{out:?}");
        (machine, now)
    }

    /// No request reaches this through the machine's inputs: the streams never make a message
    /// the connection does not allow. The test breaks that on purpose, to see the rule of the
    /// end hold when the connection ends while a request is handled.
    #[test]
    fn an_end_inside_a_request_answers_it_and_the_close_comes_last() {
        let (mut machine, now) = open();
        machine.max_body = 8;
        let request = Request::Open {
            destination: "shell:ls".into(),
        };
        let out = machine.handle(Input::Request(7, request), now);
        let lost = Error::Lost(Box::new(Error::BodyTooLong { len: 9, limit: 8 }));
        assert_eq!(lost.kind(), ErrorKind::Lost);
        // The message is not sent, the request is answered, and nothing follows the close.
        assert_eq!(
            out,
            [
                Output::Result(7, Err(lost.clone())),
                Output::Close(lost.clone())
            ]
        );
        assert!(machine.has_ended());
        // Once.
        assert!(machine.handle(Input::Tick, now).is_empty());
    }

    #[test]
    fn nothing_is_sent_once_the_connection_has_ended() {
        let (mut machine, now) = open();
        let mut out = Vec::new();
        machine.end(Error::Idle(IDLE_LIMIT), &mut out);
        machine.send(Message::new(Command::Clse, 1, 2, Bytes::new()), &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(machine.handle(Input::Tick, now), []);
    }

    #[test]
    fn results_collected_while_the_connection_ended_get_its_reason() {
        let (mut machine, _) = open();
        let results = || vec![(1, Ok(Reply::Closed)), (2, Err(Error::StreamClosed))];
        let mut out = Vec::new();
        machine.answer(results(), &mut out);
        assert_eq!(
            out,
            [
                Output::Result(1, Ok(Reply::Closed)),
                Output::Result(2, Err(Error::StreamClosed))
            ]
        );
        let reason = Error::Lost(Box::new(Error::ConnectionClosed));
        machine.end(reason.clone(), &mut out);
        out.clear();
        machine.answer(results(), &mut out);
        assert_eq!(
            out,
            [
                Output::Result(1, Err(reason.clone())),
                Output::Result(2, Err(reason))
            ]
        );
    }

    #[test]
    fn an_error_of_a_request_ends_a_connection_with_a_kind_of_an_end() {
        // Before the connection is open: a failed attempt that carries the cause.
        let now = Instant::now();
        let mut machine = AdbMachine::new(Options::default(), now);
        let mut out = Vec::new();
        machine.fail(Error::Busy("x"), &mut out);
        assert!(matches!(
            &machine.phase,
            Phase::Ended(Error::AttemptFailed(cause)) if **cause == Error::Busy("x")
        ));
        // On an open one: lost.
        let (mut machine, _) = open();
        machine.fail(Error::Busy("x"), &mut out);
        assert!(matches!(
            &machine.phase,
            Phase::Ended(Error::Lost(cause)) if **cause == Error::Busy("x")
        ));
        // An error that tells of a failed connection is the reason itself.
        assert_eq!(
            failed_attempt(Error::ConnectionClosed),
            Error::ConnectionClosed
        );
        assert_eq!(
            failed_attempt(Error::WriteStalled(ANSWER_TIMEOUT)).kind(),
            ErrorKind::ConnectionFailed
        );
    }

    #[test]
    fn the_debug_output_of_a_stream_s_user_shows_no_output_and_no_content() {
        let now = Instant::now();
        let mut collect = Collect::new(true, CommandLimits::default(), now);
        collect.output.stdout = b"private-output".to_vec();
        let file = FileWrite {
            input: Some(Bytes::from_static(b"private-content")),
            reader: Reader::new(true),
            output: 0,
            deadline: now + FILE_TIME,
            started: now,
            size: 15,
        };
        let running = Running {
            reader: Reader::new(true),
            started: now,
        };
        let users = [
            User::Opening(1),
            User::Collect(2, collect),
            User::Command {
                request: 3,
                started: true,
                running,
            },
            User::File(4, file),
        ];
        let text = format!("{users:?}");
        assert!(!text.contains("private"), "{text}");
        // 112 is the first byte of the secrets, as a debug print of bytes would show it.
        assert!(!text.contains("112"), "{text}");
        assert!(
            text.contains("Collect(2, 14 bytes of output)") && text.contains("File(4, 15 bytes)"),
            "{text}"
        );
    }
}
