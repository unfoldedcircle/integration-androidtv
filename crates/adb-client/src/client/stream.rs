//! The callers' handles of a stream (design D6, D7 of the change adb-protocol): what the TV
//! sends on it, read at the caller's pace, and what the caller writes to it.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! A handle belongs to the connection that opened its stream: it talks to that connection's
//! task and to no other, so it cannot name a stream of a later connection.
//!
//! **Reading is the flow control.** The task hands the events of one message of the TV to the
//! handle as one batch, and the TV is told that it may send more when the caller took the last
//! event of the batch. A caller that does not read leaves the TV waiting on that stream; the
//! other streams go on.

use std::collections::VecDeque;
use std::fmt;

use bytes::Bytes;
use tokio::sync::mpsc;

use super::{Control, Requests};
use crate::Error;
use crate::core::connection::Request;
use crate::core::shell::Channel;
use crate::core::stream::StreamId;

/// What a long-running command did, from [`CommandStream::recv`].
#[derive(Clone, PartialEq, Eq)]
pub enum CommandEvent {
    /// The command wrote output.
    Output {
        /// Standard output or standard error; on a TV without `shell_v2` always standard
        /// output, the combined output.
        channel: Channel,
        /// The output, never empty, in the pieces it arrived in.
        data: Bytes,
    },
    /// The command exited, with its code. The stream ends after it. Only on a TV with
    /// `shell_v2`.
    Exit(u8),
}

/// Never prints the output (design D11).
impl fmt::Debug for CommandEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Output { channel, data } => {
                write!(f, "Output({channel:?}, {} bytes)", data.len())
            }
            Self::Exit(code) => write!(f, "Exit({code})"),
        }
    }
}

/// What a stream delivers, as the task collects it.
pub(super) enum Item {
    /// Output of a command, or the bytes of a stream that is not a command.
    Output(Channel, Bytes),
    /// The exit code of a command.
    Exit(u8),
    /// The stream is closed; `None` if the TV closed it.
    Closed(Option<Error>),
}

/// The events one message of the TV brought on a stream.
#[derive(Debug, Default)]
pub(super) struct Batch {
    pub(super) events: Vec<CommandEvent>,
    /// Whether the TV waits to be told that the caller took the events.
    pub(super) acknowledge: bool,
    /// The stream is closed after the events: `Some(None)` if the TV closed it.
    pub(super) closed: Option<Option<Error>>,
}

impl Batch {
    /// Adds an event of the stream. Output asks for the caller's sign that it was taken; the
    /// close ends the stream, and nothing is acknowledged on a closed one.
    pub(super) fn add(&mut self, item: Item) {
        match item {
            Item::Output(channel, data) => {
                self.events.push(CommandEvent::Output { channel, data });
                self.acknowledge = true;
            }
            Item::Exit(code) => self.events.push(CommandEvent::Exit(code)),
            Item::Closed(error) => self.closed = Some(error),
        }
        if self.closed.is_some() {
            self.acknowledge = false;
        }
    }
}

/// The caller's end of what a stream delivers. Dropped before the stream ended, it closes the
/// stream: also inside an answer nobody took.
#[derive(Debug)]
pub(super) struct Reader {
    stream: StreamId,
    batches: mpsc::Receiver<Batch>,
    control: mpsc::UnboundedSender<Control>,
    /// The events of the batch being read.
    current: VecDeque<CommandEvent>,
    /// Whether the TV waits to be told that the caller took `current`.
    acknowledge: bool,
    /// How the stream ended, once it has: `Some(None)` if the TV closed it. Told when
    /// `current` is read.
    ended: Option<Option<Error>>,
}

impl Reader {
    pub(super) fn new(
        stream: StreamId,
        batches: mpsc::Receiver<Batch>,
        control: mpsc::UnboundedSender<Control>,
    ) -> Self {
        Self {
            stream,
            batches,
            control,
            current: VecDeque::new(),
            acknowledge: false,
            ended: None,
        }
    }

    /// The next event; `None` when the TV closed the stream, an error when it ended otherwise.
    /// The end is told again by every later call.
    ///
    /// Cancel-safe: an event is taken from the stream only by the call that returns it.
    async fn next(&mut self, requests: &Requests) -> Result<Option<CommandEvent>, Error> {
        loop {
            if let Some(event) = self.current.pop_front() {
                // The last event of what one message brought: the TV may send the next.
                if self.current.is_empty() && std::mem::take(&mut self.acknowledge) {
                    let _ = self.control.send(Control::Taken(self.stream));
                }
                return Ok(Some(event));
            }
            match &self.ended {
                Some(None) => return Ok(None),
                Some(Some(error)) => return Err(error.clone()),
                None => {}
            }
            match self.batches.recv().await {
                Some(batch) => {
                    self.current = batch.events.into();
                    self.acknowledge = batch.acknowledge;
                    self.ended = batch.closed;
                }
                // The task let go of the stream without a word: it ended with the connection,
                // or the layer closed it.
                None => self.ended = Some(Some(requests.stream_ended())),
            }
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if self.ended.is_none() {
            let _ = self.control.send(Control::Close(self.stream));
        }
    }
}

/// The write side of a stream, from [`CommandStream::writer`] or [`RawStream::writer`]: for a
/// task that writes while another reads.
///
/// It does not keep the stream open: when the handle it came from is dropped, or the stream
/// ended, every write fails with [`Error::StreamClosed`].
#[derive(Debug, Clone)]
pub struct StreamWriter {
    stream: StreamId,
    requests: Requests,
}

impl StreamWriter {
    /// Writes `data` to the stream, for a command to its standard input, and returns when the
    /// TV acknowledged all of it. Writes on a stream are sent in the order they are made. A
    /// write of no data sends nothing and is done when the writes before it are.
    ///
    /// Dropping the future does not take the write back: it is sent all the same, and only its
    /// result is not told. It is therefore safe to use in `tokio::select!`.
    ///
    /// # Errors
    ///
    /// - [`Error::NoAnswer`] if the TV did not acknowledge all of the data within
    ///   [`STREAM_WRITE_TIMEOUT`](super::STREAM_WRITE_TIMEOUT) of this call: a command that
    ///   does not read its input, for example. **The stream is closed then**, since what the TV
    ///   took of the data is not known; the connection stays open. Write what a command can
    ///   take in that time.
    /// - [`Error::StreamClosed`] if the stream is closed, or was closed before the TV
    ///   acknowledged the data; how much of it the TV took is not known.
    /// - [`Error::Busy`] if [`REQUEST_QUEUE`](super::REQUEST_QUEUE) requests wait, or more than
    ///   1 MiB would wait to be sent on the stream. Nothing of `data` is sent.
    /// - The reason the connection ended for, if it has.
    pub async fn write(&self, data: impl Into<Bytes>) -> Result<(), Error> {
        let request = Request::Write {
            stream: self.stream,
            data: data.into(),
        };
        self.requests.request(request, false).await.map(|_| ())
    }

    /// Closes the standard input of the command, after the writes before it: the command reads
    /// the end. Returns when the TV acknowledged it. As with [`StreamWriter::write`], dropping
    /// the future does not take it back.
    ///
    /// # Errors
    ///
    /// - [`Error::NotSupported`] on a TV without `shell_v2`, and on a stream of
    ///   [`Requests::open`], which is a stream of bytes: its caller writes what its destination
    ///   takes as the end of input.
    /// - [`Error::NoAnswer`], [`Error::StreamClosed`], [`Error::Busy`] and the reason the
    ///   connection ended for, as for [`StreamWriter::write`].
    pub async fn close_input(&self) -> Result<(), Error> {
        let request = Request::CloseInput {
            stream: self.stream,
        };
        self.requests.request(request, false).await.map(|_| ())
    }
}

/// A long-running command on the TV, from [`Requests::start`]: what it writes is read with
/// [`CommandStream::recv`], and its standard input written with [`CommandStream::write`].
/// Dropping it ends the command on the TV, as [`CommandStream::close`] does.
///
/// # Example
///
/// Reading and writing in one task:
///
/// ```no_run
/// # async fn example(client: adb_client::Client, mut lines: tokio::sync::mpsc::Receiver<String>)
/// # -> Result<(), adb_client::Error> {
/// use adb_client::CommandEvent;
/// let mut command = client.start("sh").await?;
/// let input = command.writer();
/// loop {
///     tokio::select! {
///         event = command.recv() => match event? {
///             Some(CommandEvent::Output { data, .. }) => println!("{} bytes", data.len()),
///             Some(CommandEvent::Exit(code)) => println!("exit code {code}"),
///             None => break,
///         },
///         Some(line) = lines.recv() => input.write(line).await?,
///     }
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Debug)]
pub struct CommandStream {
    reader: Reader,
    writer: StreamWriter,
    separated: bool,
}

impl CommandStream {
    pub(super) fn new(reader: Reader, requests: Requests, separated: bool) -> Self {
        let stream = reader.stream;
        Self {
            reader,
            writer: StreamWriter { stream, requests },
            separated,
        }
    }

    /// Whether the TV has `shell_v2`: output and error text apart, an exit code, and standard
    /// input that can be closed. If not, the output is combined, no [`CommandEvent::Exit`]
    /// comes, and [`CommandStream::close_input`] is not supported.
    #[must_use]
    pub fn separated(&self) -> bool {
        self.separated
    }

    /// What the command did next, as it arrives. `Ok(None)` when the TV closed the stream: the
    /// command has ended. The end is told again by every later call.
    ///
    /// **The TV sends more only when the caller has taken what it sent.** One message of the TV
    /// waits here, so a caller that does not call `recv` stops the command's output on the TV;
    /// the other streams of the connection go on. Only the rest of a command that ended comes
    /// without waiting, and is kept for the caller (at most
    /// [`STREAM_HELD_MAX`](crate::core::stream::STREAM_HELD_MAX)). Read to the end, or drop the
    /// handle.
    ///
    /// Cancel-safe: no event is lost when the future is dropped.
    ///
    /// # Errors
    ///
    /// How the stream ended, if the TV did not close it:
    /// - the reason the connection ended for, [`Error::Closed`] if its owner closed it;
    /// - [`Error::NoAnswer`] if a write on it was not acknowledged in time
    ///   ([`StreamWriter::write`]);
    /// - [`Error::StreamClosed`] if the TV sent more than a stream keeps for a caller that does
    ///   not read ([`STREAM_BACKLOG`](super::STREAM_BACKLOG)).
    pub async fn recv(&mut self) -> Result<Option<CommandEvent>, Error> {
        self.reader.next(&self.writer.requests).await
    }

    /// Writes to the command's standard input; see [`StreamWriter::write`].
    ///
    /// # Errors
    ///
    /// Those of [`StreamWriter::write`].
    pub async fn write(&self, data: impl Into<Bytes>) -> Result<(), Error> {
        self.writer.write(data).await
    }

    /// Closes the command's standard input; see [`StreamWriter::close_input`].
    ///
    /// # Errors
    ///
    /// Those of [`StreamWriter::close_input`].
    pub async fn close_input(&self) -> Result<(), Error> {
        self.writer.close_input().await
    }

    /// A handle to write to the command from another place than the one that reads.
    #[must_use]
    pub fn writer(&self) -> StreamWriter {
        self.writer.clone()
    }

    /// Ends the command: its stream is closed on the TV, and its place is free again. The same
    /// as dropping the handle; it does not wait for the TV.
    pub fn close(self) {
        drop(self);
    }
}

/// A stream of bytes to a destination on the TV, from [`Requests::open`]. Dropping it closes
/// the stream on the TV, as [`RawStream::close`] does.
#[derive(Debug)]
pub struct RawStream {
    reader: Reader,
    writer: StreamWriter,
}

impl RawStream {
    pub(super) fn new(reader: Reader, requests: Requests) -> Self {
        let stream = reader.stream;
        Self {
            reader,
            writer: StreamWriter { stream, requests },
        }
    }

    /// The bytes the TV sent next: the data of one of its messages, never empty. `Ok(None)`
    /// when the TV closed the stream. The end is told again by every later call.
    ///
    /// The TV sends more only when the caller has taken what it sent, as for
    /// [`CommandStream::recv`]. Cancel-safe.
    ///
    /// # Errors
    ///
    /// How the stream ended, if the TV did not close it; those of [`CommandStream::recv`].
    pub async fn recv(&mut self) -> Result<Option<Bytes>, Error> {
        loop {
            match self.reader.next(&self.writer.requests).await? {
                Some(CommandEvent::Output { data, .. }) => return Ok(Some(data)),
                // A stream of bytes has no exit code.
                Some(CommandEvent::Exit(_)) => {}
                None => return Ok(None),
            }
        }
    }

    /// Writes bytes to the stream; see [`StreamWriter::write`].
    ///
    /// # Errors
    ///
    /// Those of [`StreamWriter::write`].
    pub async fn write(&self, data: impl Into<Bytes>) -> Result<(), Error> {
        self.writer.write(data).await
    }

    /// A handle to write to the stream from another place than the one that reads.
    #[must_use]
    pub fn writer(&self) -> StreamWriter {
        self.writer.clone()
    }

    /// Closes the stream on the TV; its place is free again. The same as dropping the handle;
    /// it does not wait for the TV.
    pub fn close(self) {
        drop(self);
    }
}
