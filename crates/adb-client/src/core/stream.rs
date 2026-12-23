//! The streams of a connection and their flow control (design D6 of the change adb-protocol),
//! without I/O and without a clock.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! A stream is a channel of bytes to a destination on the TV, for example a shell command. The
//! [`Streams`] of a connection know nothing about what a stream carries: commands and the
//! liveness round trip are built on them.
//!
//! - **Numbers.** The client numbers its streams from 1 and never uses a number twice on a
//!   connection; the TV has a number of its own for each stream.
//! - **Opening.** `OPEN` is answered with `OKAY` and the TV's number (open), with `CLSE`
//!   (refused), or not within [`OPEN_TIMEOUT`] (no answer). At most [`MAX_STREAMS`] streams are
//!   open or opening; a further one is refused as busy, and nothing is sent.
//! - **Writing.** After a `WRTE` the sender waits for `OKAY` before the next one on that stream.
//!   A write is cut into bodies the connection allows, one `WRTE` is on its way at a time, and
//!   the rest waits: at most [`STREAM_QUEUE_MAX`] bytes per stream. A write is done when the TV
//!   acknowledged all of it.
//! - **Reading.** A `WRTE` of the TV is acknowledged only when [`Streams::data_taken`] says its
//!   data was taken, so a reader that stops stops the TV on that stream, and on no other.
//! - **What comes without waiting.** When the command behind a stream ended, Android's daemon
//!   sends the rest of its output at once, without waiting for `OKAY`, and closes the stream.
//!   That data waits here, at most [`STREAM_HELD_MAX`] bytes, and is handed out one body after
//!   the other as the reader takes them; the end of the stream is told with the last one.
//! - **Closing.** `CLSE` from either side ends the stream. A message for a stream that is not
//!   open is answered with `CLSE`, except a `CLSE`.

use std::collections::VecDeque;
use std::fmt;
use std::time::{Duration, Instant};

use bytes::Bytes;
use tracing::{debug, trace};

use super::message::{Command, Message};
use crate::{Error, ProtocolError};

/// The most streams of a connection that are open or opening at the same time.
pub const MAX_STREAMS: usize = 8;

/// Limit for the TV's answer to `OPEN`. When it passes, "no answer" is reported and the stream
/// is closed; the connection stays.
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(10);

/// The most bytes that wait to be sent on one stream, not counting the `WRTE` on its way: 1 MiB.
/// A write that would exceed it is refused as busy.
pub const STREAM_QUEUE_MAX: usize = 1024 * 1024;

/// The most bytes of the TV that wait on one stream because they came before the data before them
/// was taken: 1 MiB. Android's daemon sends that way what is left in the socket between it and a
/// command that ended, a few hundred KiB. A TV that sends more ignores the flow control, which is
/// a protocol error.
pub const STREAM_HELD_MAX: usize = 1024 * 1024;

/// The most messages those bytes may come in: with the smallest body the TV may announce (4096),
/// as many as [`STREAM_HELD_MAX`] holds.
const HELD_MESSAGES_MAX: usize = 256;

/// The client's number of a stream: unique on its connection, counted from 1.
///
/// Only the core creates one, when a stream is opened. **It is valid only for the machine that
/// issued it**: every connection counts from 1 again, so an id kept from an earlier connection
/// names another stream of the next one, or none. The layer drops its ids with the connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StreamId(u32);

impl StreamId {
    /// The number, as it is sent to the TV.
    #[must_use]
    pub const fn number(self) -> u32 {
        self.0
    }
}

impl fmt::Display for StreamId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Names a write of a stream's user, to tell which write is done or was not finished. The core
/// of the connection uses the number of the caller's request.
pub type WriteTag = u64;

/// What happened to a stream.
pub enum StreamEvent {
    /// The TV opened the stream.
    Opened(StreamId),
    /// The stream was not opened and is closed: [`Error::StreamRefused`] if the TV answered with
    /// `CLSE`, [`Error::NoAnswer`] if it did not answer within [`OPEN_TIMEOUT`].
    OpenFailed(StreamId, Error),
    /// The TV sent data. No more is handed out on this stream until [`Streams::data_taken`].
    Data(StreamId, Bytes),
    /// The TV acknowledged all the data of a write.
    Written(StreamId, WriteTag),
    /// The TV closed the stream and did not acknowledge these writes in full, while data of the
    /// stream still waits to be taken: [`StreamEvent::Closed`] follows with the last of it.
    Unfinished(StreamId, Vec<WriteTag>),
    /// The TV closed the stream, and all of its data was handed out.
    Closed {
        /// The stream.
        stream: StreamId,
        /// The writes the TV did not acknowledge in full.
        unfinished: Vec<WriteTag>,
    },
}

/// Never prints the data (design D11).
impl fmt::Debug for StreamEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Opened(stream) => write!(f, "Opened({stream})"),
            Self::OpenFailed(stream, error) => write!(f, "OpenFailed({stream}, {error:?})"),
            Self::Data(stream, data) => write!(f, "Data({stream}, {} bytes)", data.len()),
            Self::Written(stream, tag) => write!(f, "Written({stream}, {tag})"),
            Self::Unfinished(stream, writes) => write!(f, "Unfinished({stream}, {writes:?})"),
            Self::Closed { stream, unfinished } => {
                write!(f, "Closed({stream}, unfinished {unfinished:?})")
            }
        }
    }
}

/// A stream that ended with its connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndedStream {
    /// The stream.
    pub stream: StreamId,
    /// Whether the TV had opened it; if not, its `OPEN` was not answered yet.
    pub open: bool,
    /// The writes the TV did not acknowledge in full.
    pub unfinished: Vec<WriteTag>,
}

/// Where a stream stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// `OPEN` is sent; the TV's answer is awaited until the deadline.
    Opening(Instant),
    /// The TV answered `OKAY`; its number of the stream.
    Open(u32),
    /// The TV closed the stream, and data of it is still held for the reader.
    Draining,
}

/// A write that is not acknowledged in full.
struct PendingWrite {
    tag: WriteTag,
    /// What is not sent yet.
    rest: Bytes,
}

struct Stream {
    id: StreamId,
    state: State,
    /// The writes that are not acknowledged in full, the oldest first. Only the first one has
    /// data on its way.
    writes: VecDeque<PendingWrite>,
    /// Whether a `WRTE` is sent and not acknowledged.
    in_flight: bool,
    /// The bytes of `writes` that are not sent yet.
    waiting: usize,
    /// Whether a `WRTE` of the TV was handed out and not taken yet.
    unacknowledged: bool,
    /// What the TV sent after that without waiting, the oldest first. Empty unless
    /// `unacknowledged`.
    held: VecDeque<Bytes>,
    /// Whether the stream counts for [`MAX_STREAMS`]; not the reserved one.
    counted: bool,
}

impl Stream {
    /// Sends the next `WRTE` if none is on its way.
    fn pump(&mut self, max_body: usize, out: &mut Vec<Message>) {
        let State::Open(remote) = self.state else {
            return;
        };
        if self.in_flight {
            return;
        }
        let Some(write) = self.writes.front_mut() else {
            return;
        };
        let body = write.rest.split_to(write.rest.len().min(max_body));
        self.waiting -= body.len();
        self.in_flight = true;
        trace!(stream = %self.id, len = body.len(), waiting = self.waiting, "data sent");
        out.push(Message::new(Command::Wrte, self.id.0, remote, body));
    }

    fn unfinished(&mut self) -> Vec<WriteTag> {
        self.writes.drain(..).map(|write| write.tag).collect()
    }
}

/// The streams of one connection.
///
/// Every function takes what happened and adds the messages to send to `out`, in order, and what
/// the users of the streams have to know to `events`. Nothing here encodes or sends.
pub struct Streams {
    /// The largest body of the connection.
    max_body: usize,
    /// The number of the next stream; `None` when all numbers are used.
    next: Option<u32>,
    /// The streams that are open or opening: at most [`MAX_STREAMS`].
    streams: Vec<Stream>,
}

/// Never prints the data that waits (design D11).
impl fmt::Debug for Streams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Streams")
            .field("max_body", &self.max_body)
            .field("next", &self.next)
            .field("streams", &self.streams.len())
            .finish()
    }
}

impl Streams {
    /// No streams, on a connection whose largest body is `max_body`.
    #[must_use]
    pub fn new(max_body: usize) -> Self {
        Self {
            max_body,
            next: Some(1),
            streams: Vec::new(),
        }
    }

    /// The streams that are open or opening.
    #[must_use]
    pub fn len(&self) -> usize {
        self.streams.len()
    }

    /// Whether no stream is open or opening.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.streams.is_empty()
    }

    /// Whether the TV opened `stream` and its end was not told yet.
    #[must_use]
    pub fn is_open(&self, stream: StreamId) -> bool {
        self.streams
            .iter()
            .any(|s| s.id == stream && !matches!(s.state, State::Opening(_)))
    }

    /// Asks the TV to open a stream to `destination`, for example `shell:ls`. The answer comes
    /// as [`StreamEvent::Opened`] or [`StreamEvent::OpenFailed`].
    ///
    /// # Errors
    ///
    /// Nothing is sent and no stream number is used:
    /// - [`Error::Busy`] if [`MAX_STREAMS`] streams are open or opening, or the numbers of the
    ///   connection are used up;
    /// - [`Error::InvalidRequest`] if the destination holds a zero byte, which ends it for the
    ///   TV;
    /// - [`Error::BodyTooLong`] if the destination with its closing zero byte is longer than the
    ///   largest body of the connection.
    pub fn open(
        &mut self,
        destination: &str,
        now: Instant,
        out: &mut Vec<Message>,
    ) -> Result<StreamId, Error> {
        if self.streams.iter().filter(|s| s.counted).count() >= MAX_STREAMS {
            return Err(Error::Busy("the most streams of a connection are open"));
        }
        self.start(destination, true, now, out)
    }

    /// As [`Streams::open`], in the one slot beyond [`MAX_STREAMS`] that the core keeps for the
    /// liveness round trip (design D9): it does not count for the limit, and is busy while a
    /// stream opened this way is open or opening.
    ///
    /// # Errors
    ///
    /// Those of [`Streams::open`]; [`Error::Busy`] if the slot is taken.
    pub fn open_reserved(
        &mut self,
        destination: &str,
        now: Instant,
        out: &mut Vec<Message>,
    ) -> Result<StreamId, Error> {
        if self.streams.iter().any(|s| !s.counted) {
            return Err(Error::Busy("the reserved stream is open"));
        }
        self.start(destination, false, now, out)
    }

    fn start(
        &mut self,
        destination: &str,
        counted: bool,
        now: Instant,
        out: &mut Vec<Message>,
    ) -> Result<StreamId, Error> {
        if destination.as_bytes().contains(&0) {
            return Err(Error::InvalidRequest("a destination with a zero byte"));
        }
        let len = destination.len() + 1;
        if len > self.max_body {
            return Err(Error::BodyTooLong {
                len,
                limit: self.max_body,
            });
        }
        let number = self
            .next
            .ok_or(Error::Busy("the stream numbers of the connection are used"))?;
        self.next = number.checked_add(1);
        let id = StreamId(number);
        self.streams.push(Stream {
            id,
            state: State::Opening(now + OPEN_TIMEOUT),
            writes: VecDeque::new(),
            in_flight: false,
            waiting: 0,
            unacknowledged: false,
            held: VecDeque::new(),
            counted,
        });
        let mut body = Vec::with_capacity(len);
        body.extend_from_slice(destination.as_bytes());
        body.push(0);
        // The service only: a command and its arguments are not for the log (design D11).
        debug!(stream = %id, service = service_of(destination), len, "opening a stream");
        out.push(Message::new(Command::Open, number, 0, body));
        Ok(id)
    }

    /// Queues `data` for `stream`, and sends as much of it as the TV has room for: one `WRTE` of
    /// at most the connection's largest body, the next after each `OKAY`. When the TV
    /// acknowledged all of it, [`StreamEvent::Written`] comes with `tag`; for no data, at once.
    ///
    /// # Errors
    ///
    /// Nothing of `data` is sent or kept:
    /// - [`Error::StreamClosed`] if the stream is not open;
    /// - [`Error::Busy`] if more than [`STREAM_QUEUE_MAX`] bytes would wait behind the `WRTE`
    ///   on its way.
    pub fn write(
        &mut self,
        stream: StreamId,
        tag: WriteTag,
        data: Bytes,
        out: &mut Vec<Message>,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), Error> {
        let max_body = self.max_body;
        let Some(s) = self.open_stream(stream) else {
            return Err(Error::StreamClosed);
        };
        if data.is_empty() && s.writes.is_empty() {
            events.push(StreamEvent::Written(stream, tag));
            return Ok(());
        }
        // What is sent at once does not wait.
        let at_once = if s.in_flight || !s.writes.is_empty() {
            0
        } else {
            data.len().min(max_body)
        };
        if s.waiting + data.len() - at_once > STREAM_QUEUE_MAX {
            debug!(%stream, len = data.len(), waiting = s.waiting, "a write refused: the queue is full");
            return Err(Error::Busy("too much data waits for the stream"));
        }
        s.waiting += data.len();
        s.writes.push_back(PendingWrite { tag, rest: data });
        s.pump(max_body, out);
        Ok(())
    }

    /// The data of the last [`StreamEvent::Data`] of `stream` was taken: the TV may send more,
    /// and what it sent already is handed out next. Without data that waits to be taken, or for
    /// a stream that is closed, nothing happens.
    pub fn data_taken(
        &mut self,
        stream: StreamId,
        out: &mut Vec<Message>,
        events: &mut Vec<StreamEvent>,
    ) {
        let Some(index) = self.streams.iter().position(|s| s.id == stream) else {
            return;
        };
        let s = &mut self.streams[index];
        if !std::mem::take(&mut s.unacknowledged) {
            return;
        }
        if let State::Open(remote) = s.state {
            out.push(Message::new(Command::Okay, stream.0, remote, Bytes::new()));
        }
        if let Some(data) = s.held.pop_front() {
            s.unacknowledged = true;
            events.push(StreamEvent::Data(stream, data));
        }
        if s.state == State::Draining && s.held.is_empty() {
            debug!(%stream, "the last data of a stream the TV closed is handed out");
            self.streams.swap_remove(index);
            events.push(StreamEvent::Closed {
                stream,
                unfinished: Vec::new(),
            });
        }
    }

    /// The streams with a write named `tag` that the TV did not acknowledge in full.
    pub fn writing(&self, tag: WriteTag) -> impl Iterator<Item = StreamId> + '_ {
        self.streams
            .iter()
            .filter(move |s| s.writes.iter().any(|write| write.tag == tag))
            .map(|s| s.id)
    }

    /// Closes `stream` and returns the writes the TV did not acknowledge in full, or `None` if
    /// there is no such stream (any more).
    ///
    /// The TV is told with `CLSE`. A stream that is still opening has no number of the TV to
    /// close: nothing is sent, and the TV's late `OKAY` is answered with `CLSE` then.
    pub fn close(&mut self, stream: StreamId, out: &mut Vec<Message>) -> Option<Vec<WriteTag>> {
        let index = self.streams.iter().position(|s| s.id == stream)?;
        let mut s = self.streams.swap_remove(index);
        if let State::Open(remote) = s.state {
            out.push(Message::new(Command::Clse, stream.0, remote, Bytes::new()));
        }
        debug!(%stream, "stream closed by the client");
        Some(s.unfinished())
    }

    /// Handles a stream message of the TV: `OPEN`, `OKAY`, `WRTE` or `CLSE`. Other commands are
    /// not for the streams and are ignored.
    ///
    /// # Errors
    ///
    /// [`ProtocolError::UnacknowledgedData`] if the TV sent more than [`STREAM_HELD_MAX`] on a
    /// stream whose data before was not acknowledged: it ignores the flow control, and the
    /// connection has to end.
    pub fn on_message(
        &mut self,
        message: Message,
        out: &mut Vec<Message>,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ProtocolError> {
        // The TV's number comes first, the client's second.
        let (remote, local) = (message.arg0, message.arg1);
        match message.command {
            Command::Open => {
                // The client offers no destinations: a failed `OPEN` is a `CLSE` from stream 0.
                debug!(remote, "the TV asked to open a stream, refused");
                if remote != 0 {
                    out.push(Message::new(Command::Clse, 0, remote, Bytes::new()));
                }
            }
            Command::Okay => self.on_okay(remote, local, out, events),
            Command::Wrte => return self.on_data(remote, local, message.body, out, events),
            Command::Clse => self.on_close(remote, local, events),
            Command::Cnxn | Command::Auth | Command::Stls => {}
        }
        Ok(())
    }

    /// Fails the streams whose `OPEN` was not answered by `now`.
    pub fn expire(&mut self, now: Instant, events: &mut Vec<StreamEvent>) {
        self.streams.retain(|s| match s.state {
            State::Opening(deadline) if now >= deadline => {
                debug!(stream = %s.id, "no answer to the request to open a stream");
                events.push(StreamEvent::OpenFailed(
                    s.id,
                    Error::NoAnswer(OPEN_TIMEOUT, "the request to open a stream"),
                ));
                false
            }
            _ => true,
        });
    }

    /// When [`Streams::expire`] has something to do next.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        self.streams
            .iter()
            .filter_map(|s| match s.state {
                State::Opening(deadline) => Some(deadline),
                State::Open(_) | State::Draining => None,
            })
            .min()
    }

    /// The connection ended: every stream ends with it. Nothing is sent.
    pub fn end(&mut self) -> Vec<EndedStream> {
        self.streams
            .drain(..)
            .map(|mut s| EndedStream {
                stream: s.id,
                open: !matches!(s.state, State::Opening(_)),
                unfinished: s.unfinished(),
            })
            .collect()
    }

    fn open_stream(&mut self, stream: StreamId) -> Option<&mut Stream> {
        self.streams
            .iter_mut()
            .find(|s| s.id == stream && matches!(s.state, State::Open(_)))
    }

    fn on_okay(
        &mut self,
        remote: u32,
        local: u32,
        out: &mut Vec<Message>,
        events: &mut Vec<StreamEvent>,
    ) {
        if remote == 0 {
            debug!(local, "OKAY without the TV's stream number, ignored");
            return;
        }
        let max_body = self.max_body;
        let Some(s) = self.streams.iter_mut().find(|s| s.id.0 == local) else {
            // For example the late answer to an `OPEN` that was given up.
            debug!(local, remote, "OKAY for a stream that is not open, closed");
            out.push(Message::new(Command::Clse, local, remote, Bytes::new()));
            return;
        };
        match s.state {
            State::Opening(_) => {
                s.state = State::Open(remote);
                debug!(stream = %s.id, remote, "stream open");
                events.push(StreamEvent::Opened(s.id));
            }
            State::Open(known) if known == remote => {
                if !s.in_flight {
                    debug!(stream = %s.id, "OKAY without data on its way, ignored");
                    return;
                }
                s.in_flight = false;
                // The write whose last data was acknowledged, and writes without data behind it.
                while s.writes.front().is_some_and(|write| write.rest.is_empty())
                    && let Some(write) = s.writes.pop_front()
                {
                    events.push(StreamEvent::Written(s.id, write.tag));
                }
                s.pump(max_body, out);
            }
            State::Draining => debug!(local, "OKAY for a stream the TV closed, ignored"),
            State::Open(_) => {
                debug!(
                    local,
                    remote, "OKAY with another stream number of the TV, closed"
                );
                out.push(Message::new(Command::Clse, local, remote, Bytes::new()));
            }
        }
    }

    fn on_data(
        &mut self,
        remote: u32,
        local: u32,
        data: Bytes,
        out: &mut Vec<Message>,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ProtocolError> {
        if remote == 0 {
            debug!(local, "WRTE without the TV's stream number, ignored");
            return Ok(());
        }
        let stream = self
            .streams
            .iter_mut()
            .find(|s| s.id.0 == local && s.state == State::Open(remote));
        let Some(s) = stream else {
            debug!(
                local,
                remote,
                len = data.len(),
                "WRTE for a stream that is not open, closed"
            );
            out.push(Message::new(Command::Clse, local, remote, Bytes::new()));
            return Ok(());
        };
        if data.is_empty() {
            // Nothing to take. While other data waits, its `OKAY` is the one the TV gets.
            if !s.unacknowledged {
                out.push(Message::new(Command::Okay, local, remote, Bytes::new()));
            }
            return Ok(());
        }
        if s.unacknowledged {
            let held = s.held.iter().map(Bytes::len).sum::<usize>() + data.len();
            if held > STREAM_HELD_MAX || s.held.len() >= HELD_MESSAGES_MAX {
                return Err(ProtocolError::UnacknowledgedData { stream: local });
            }
            debug!(stream = %s.id, len = data.len(), held, "data before the last was taken, held");
            // A copy: the body is a part of the buffer it was received in, and would keep all of
            // it in memory, which the limits do not count.
            s.held.push_back(Bytes::copy_from_slice(&data));
            return Ok(());
        }
        trace!(stream = %s.id, len = data.len(), "data received");
        s.unacknowledged = true;
        events.push(StreamEvent::Data(s.id, data));
        Ok(())
    }

    fn on_close(&mut self, remote: u32, local: u32, events: &mut Vec<StreamEvent>) {
        // Older daemons close an open stream with 0 as their number too, and AOSP's client takes
        // it; with another number the `CLSE` is not for this stream.
        let index = self.streams.iter().position(|s| {
            s.id.0 == local
                && match s.state {
                    State::Opening(_) => true,
                    State::Open(known) => remote == 0 || known == remote,
                    State::Draining => false,
                }
        });
        let Some(index) = index else {
            debug!(local, remote, "CLSE for a stream that is not open, ignored");
            return;
        };
        let s = &mut self.streams[index];
        if !s.held.is_empty() {
            debug!(stream = %s.id, held = s.held.len(), "stream closed by the TV, with data to take");
            s.state = State::Draining;
            s.in_flight = false;
            s.waiting = 0;
            let unfinished = s.unfinished();
            if !unfinished.is_empty() {
                events.push(StreamEvent::Unfinished(s.id, unfinished));
            }
            return;
        }
        let mut s = self.streams.swap_remove(index);
        match s.state {
            State::Opening(_) => {
                debug!(stream = %s.id, "the TV refused to open the stream");
                events.push(StreamEvent::OpenFailed(s.id, Error::StreamRefused));
            }
            State::Open(_) | State::Draining => {
                debug!(stream = %s.id, "stream closed by the TV");
                events.push(StreamEvent::Closed {
                    stream: s.id,
                    unfinished: s.unfinished(),
                });
            }
        }
    }
}

/// The service of a destination, for the log: what stands before the first `:`, for example
/// `shell,v2,raw`. Empty if there is no `:` or the part is long: then the text may be anything.
pub(super) fn service_of(destination: &str) -> &str {
    match destination.split_once(':') {
        Some((service, _)) if service.len() <= 32 => service,
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_gets_the_service_of_a_destination_only() {
        assert_eq!(
            service_of("shell,v2,raw:cat /sdcard/secret"),
            "shell,v2,raw"
        );
        assert_eq!(service_of("shell:ls"), "shell");
        assert_eq!(service_of("ping:"), "ping");
        assert_eq!(service_of("no colon in a private text"), "");
        assert_eq!(
            service_of("a private text that is long and has its colon late: x"),
            ""
        );
    }

    fn okay(remote: u32, local: StreamId) -> Message {
        Message::new(Command::Okay, remote, local.number(), Bytes::new())
    }

    #[test]
    fn a_stream_is_open_between_the_tv_s_answer_and_its_close() {
        let now = Instant::now();
        let mut streams = Streams::new(4096);
        let (mut out, mut events) = (Vec::new(), Vec::new());
        assert!(streams.is_empty());
        let id = streams.open("shell:ls", now, &mut out).expect("opens");
        assert_eq!((streams.len(), streams.is_open(id)), (1, false));
        assert_eq!(streams.deadline(), Some(now + OPEN_TIMEOUT));
        streams
            .on_message(okay(7, id), &mut out, &mut events)
            .expect("handled");
        assert!(matches!(events[..], [StreamEvent::Opened(opened)] if opened == id));
        assert_eq!((streams.len(), streams.is_open(id)), (1, true));
        assert_eq!(streams.deadline(), None);
        assert_eq!(streams.close(id, &mut out), Some(Vec::new()));
        assert_eq!((streams.len(), streams.is_open(id)), (0, false));
        // Gone: a second close finds nothing.
        assert_eq!(streams.close(id, &mut out), None);
        assert_eq!(
            out.iter().map(|m| m.command).collect::<Vec<_>>(),
            [Command::Open, Command::Clse]
        );
    }

    #[test]
    fn a_write_that_is_not_acknowledged_is_found_by_its_tag() {
        let now = Instant::now();
        let mut streams = Streams::new(4096);
        let (mut out, mut events) = (Vec::new(), Vec::new());
        let first = streams.open("shell:a", now, &mut out).expect("opens");
        let second = streams.open("shell:b", now, &mut out).expect("opens");
        for id in [first, second] {
            streams
                .on_message(okay(7 + id.number(), id), &mut out, &mut events)
                .expect("handled");
        }
        let data = Bytes::from_static(b"data");
        for (stream, tag) in [(first, 11), (second, 12), (second, 13)] {
            streams
                .write(stream, tag, data.clone(), &mut out, &mut events)
                .expect("queued");
        }
        assert_eq!(streams.writing(11).collect::<Vec<_>>(), [first]);
        assert_eq!(streams.writing(13).collect::<Vec<_>>(), [second]);
        assert_eq!(streams.writing(14).count(), 0);
        // Acknowledged in full: not found any more.
        streams
            .on_message(okay(7 + first.number(), first), &mut out, &mut events)
            .expect("handled");
        assert_eq!(streams.writing(11).count(), 0);
    }

    #[test]
    fn the_reserved_slot_is_one_beyond_the_limit() {
        let now = Instant::now();
        let mut streams = Streams::new(4096);
        let mut out = Vec::new();
        for _ in 0..MAX_STREAMS {
            streams.open("shell:x", now, &mut out).expect("opens");
        }
        assert!(matches!(
            streams.open("shell:x", now, &mut out),
            Err(Error::Busy(_))
        ));
        let reserved = streams
            .open_reserved("ping:", now, &mut out)
            .expect("opens beyond the limit");
        assert_eq!(streams.len(), MAX_STREAMS + 1);
        // One at a time.
        assert_eq!(
            streams.open_reserved("ping:", now, &mut out),
            Err(Error::Busy("the reserved stream is open"))
        );
        // It does not count for the limit: with one of the others closed, there is room.
        let first = StreamId(1);
        streams.close(first, &mut out);
        streams.open("shell:x", now, &mut out).expect("opens");
        streams.close(reserved, &mut out);
        streams
            .open_reserved("ping:", now, &mut out)
            .expect("opens again");
    }

    #[test]
    fn closing_a_stream_that_is_still_opening_sends_nothing() {
        let now = Instant::now();
        let mut streams = Streams::new(4096);
        let (mut out, mut events) = (Vec::new(), Vec::new());
        let id = streams.open("shell:ls", now, &mut out).expect("opens");
        out.clear();
        // There is no number of the TV to close yet.
        assert_eq!(streams.close(id, &mut out), Some(Vec::new()));
        assert!(out.is_empty(), "{out:?}");
        streams.expire(now + OPEN_TIMEOUT, &mut events);
        assert!(events.is_empty(), "{events:?}");
        // The TV's late answer closes its side.
        streams
            .on_message(okay(7, id), &mut out, &mut events)
            .expect("handled");
        assert_eq!(out, [Message::new(Command::Clse, 1, 7, Bytes::new())]);
        assert!(events.is_empty(), "{events:?}");
    }

    #[test]
    fn the_end_of_the_connection_lists_every_stream_with_its_writes() {
        let now = Instant::now();
        let mut streams = Streams::new(4096);
        let (mut out, mut events) = (Vec::new(), Vec::new());
        let open = streams.open("shell:a", now, &mut out).expect("opens");
        let opening = streams.open("shell:b", now, &mut out).expect("opens");
        streams
            .on_message(okay(7, open), &mut out, &mut events)
            .expect("handled");
        for tag in [11, 12] {
            streams
                .write(
                    open,
                    tag,
                    Bytes::from_static(b"data"),
                    &mut out,
                    &mut events,
                )
                .expect("queued");
        }
        out.clear();
        let ended = streams.end();
        assert_eq!(
            ended,
            [
                EndedStream {
                    stream: open,
                    open: true,
                    unfinished: vec![11, 12]
                },
                EndedStream {
                    stream: opening,
                    open: false,
                    unfinished: Vec::new()
                },
            ]
        );
        assert!(streams.is_empty());
        assert!(out.is_empty(), "nothing is sent: {out:?}");
        // The numbers are not used again.
        let next = streams.open("shell:c", now, &mut out).expect("opens");
        assert_eq!(next.number(), 3);
    }

    #[test]
    fn the_debug_output_shows_no_data() {
        let now = Instant::now();
        let mut streams = Streams::new(4096);
        let (mut out, mut events) = (Vec::new(), Vec::new());
        let id = streams
            .open("shell:private-command", now, &mut out)
            .expect("opens");
        streams
            .on_message(
                Message::new(Command::Okay, 7, id.number(), Bytes::new()),
                &mut out,
                &mut events,
            )
            .expect("handled");
        streams
            .write(
                id,
                1,
                Bytes::from_static(b"private-input"),
                &mut out,
                &mut events,
            )
            .expect("queued");
        streams
            .on_message(
                Message::new(Command::Wrte, 7, id.number(), &b"private-output"[..]),
                &mut out,
                &mut events,
            )
            .expect("handled");
        let text = format!("{streams:?} {events:?} {out:?}");
        assert!(!text.contains("private"), "{text}");
        assert!(text.contains("Data(1, 14 bytes)"), "{text}");
    }
}
