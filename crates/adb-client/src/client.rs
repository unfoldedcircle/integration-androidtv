//! The Tokio layer around the core of a connection (design D1, D6, D9 and Bounds of the change
//! adb-protocol).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! [`Client::connect`] opens the TCP connection and returns once the TV opened the ADB
//! connection, or with the reason it did not. A task then owns the socket and the timers: it
//! hands every read to the [core](crate::core::connection), executes what the core asks for,
//! passes the callers' requests on and delivers answers and events. What the protocol asks for
//! is decided in the core (ADR 0005); the layer acts on the connection only through the core's
//! inputs and requests.
//!
//! What the layer adds to the core:
//!
//! - **The socket.** `TCP_NODELAY`; each message is one write; a write the TV does not take
//!   within [`WRITE_TIMEOUT`] ends the connection as lost ([`Error::WriteStalled`]).
//! - **The signature.** The TV's token is signed with the [`Key`] on a blocking thread, so the
//!   task goes on while it is made; the core never holds the key.
//! - **A queue of requests** of [`REQUEST_QUEUE`]; a request beyond it is refused as
//!   [`Error::Busy`].
//! - **Giving up.** A caller that drops a request it waits for, or the handle of a stream,
//!   gives it up: its stream on the TV is closed and its place is free again.
//! - **A limit for a write on a stream**, [`STREAM_WRITE_TIMEOUT`]: the core has none. A command
//!   that does not read its input leaves a write unacknowledged without the connection being
//!   dead, so the write ends as [`Error::NoAnswer`] and takes only its stream with it.
//! - **Reading at the caller's pace.** What a stream delivers waits in a bounded queue of its
//!   own ([`STREAM_BACKLOG`]), and the TV is told to send more only when the caller took what
//!   one message brought. A caller that does not read stops the TV on that stream, and on no
//!   other.
//!
//! The connection ends when the [`Client`] is closed or dropped, when the TV closes it, when
//! nothing was received for 25 s, when a write stalls, or for a protocol error;
//! [`Client::closed`] tells why. The client never reconnects (ADR 0003).
//!
//! Nothing secret is logged: no key, token or signature, no command beyond its program, no data
//! (design D11).

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bytes::Bytes;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tracing::{debug, trace};

use crate::core::command::{CommandLimits, CommandOutput, SHELL_V2};
use crate::core::connection::{
    AdbMachine, ConnectionInfo, Event, Input, KeyOffer, Options as MachineOptions, Output, Reply,
    Request, RequestId, Token,
};
use crate::core::liveness::IDLE_LIMIT;
use crate::core::shell::Channel;
use crate::core::stream::StreamId;
use crate::{Error, Key, KeyError};

mod stream;
#[cfg(test)]
mod tests;

use stream::{Batch, Item, Reader};
pub use stream::{CommandEvent, CommandStream, RawStream, StreamWriter};

/// Limit for the TCP connection to be made, by default. When it passes, the attempt has failed
/// ([`Error::Timeout`]).
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How long the TV may take to accept one write on the socket before the connection counts as
/// lost ([`Error::WriteStalled`]).
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// How long the TV may take to acknowledge all the data of a write on a stream, or the close of
/// a command's standard input, from the moment the task takes the request. When it passes, the
/// write ends as [`Error::NoAnswer`] and its stream is closed; the connection stays.
///
/// Longer than the silence that ends the connection ([`IDLE_LIMIT`]): a TV whose Wi-Fi pauses
/// acknowledges nothing either, and whether it is gone is the connection's to say. With 10 s, one
/// pause ended a command while the connection did not count as lost yet (a Philips TV in #292).
pub const STREAM_WRITE_TIMEOUT: Duration = Duration::from_secs(30);

const _: () = assert!(STREAM_WRITE_TIMEOUT.as_secs() > IDLE_LIMIT.as_secs());

/// Requests waiting for the task; a request beyond is refused as busy.
pub const REQUEST_QUEUE: usize = 16;

/// What waits for a caller that does not read a stream: the events of this many messages of the
/// TV. One of them holds data, since the TV sends no more before the caller took it; the others
/// are an exit code and the close. A TV that sends more ends the stream, not the connection.
pub const STREAM_BACKLOG: usize = 4;

/// Events kept for a receiver of [`Client::events`] that falls behind; older ones are dropped.
const EVENT_QUEUE: usize = 16;

/// Size of one read from the connection.
const READ_SIZE: usize = 16 * 1024;

/// How long the socket is read once more before a connection ends for its silence.
///
/// After a standstill of the program (the computer slept, the process was stopped) the time of the
/// silence is over, and what the TV sent meanwhile waits in the socket: a sign of life. The task
/// does not see it at once, since the runtime has not asked the system yet.
const LAST_LOOK: Duration = Duration::from_millis(100);

/// What woke the task of a connection.
enum Woke {
    Read(std::io::Result<usize>),
    Signed(Result<Vec<u8>, Error>),
    Control(Control),
    Command(Command),
    Time,
}

/// How to connect.
#[derive(Debug, Clone)]
pub struct Options {
    /// The client's key. A TV that asks for authorisation gets its token signed with it.
    pub key: Arc<Key>,
    /// The offer of the key to a TV that does not know it; `None` by default. With an offer
    /// such a TV shows the dialog "Allow USB debugging?", so give one only while the user is in
    /// the setup. Without one, the attempt ends as [`Error::NotAuthorised`] and nothing appears
    /// on the TV.
    pub offer: Option<KeyOffer>,
    /// Limit for the TCP connection to be made ([`CONNECT_TIMEOUT`] by default). The limits of
    /// the TV's answers after that are the core's, 10 s each, and the wait of the offer.
    pub connect_timeout: Duration,
}

impl Options {
    /// Options for `key`, without an offer, with [`CONNECT_TIMEOUT`].
    #[must_use]
    pub fn new(key: impl Into<Arc<Key>>) -> Self {
        Self {
            key: key.into(),
            offer: None,
            connect_timeout: CONNECT_TIMEOUT,
        }
    }

    /// The same options with the offer of the key under `name`, which the TV shows and stores
    /// with the key. `wait` is the time the user has to confirm the dialog on the TV, at most
    /// 1 h; when it passes, the attempt ends as [`Error::NotConfirmed`].
    ///
    /// # Errors
    ///
    /// Those of [`KeyOffer::new`]: [`Error::Name`] for a name that is not allowed,
    /// [`Error::InvalidRequest`] for a wait over 1 h. The offer is made here, so nothing is sent
    /// to a TV for options that are refused.
    pub fn offer_key(mut self, name: &str, wait: Duration) -> Result<Self, Error> {
        self.offer = Some(KeyOffer::new(&self.key, name, wait)?);
        Ok(self)
    }
}

/// Something that happened on the connection without a request, from [`Client::events`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConnectionEvent {
    /// The TV answered the liveness round trip; its time from the request to the answer. One
    /// is made after 10 s without anything received (design D9).
    RoundTrip(Duration),
}

/// A request for the task, with where to send the answer.
struct Command {
    id: RequestId,
    request: Request,
    reply: oneshot::Sender<Result<Answer, Error>>,
    /// Whether the request is not made if its caller is gone before the task takes it.
    cancel_on_drop: bool,
}

/// The answer to a request, with the caller's end of the stream it opened.
#[derive(Debug)]
struct Answer {
    reply: Reply,
    /// For [`Reply::Opened`] and [`Reply::CommandStarted`]. Dropped unread, it closes the stream.
    reader: Option<Reader>,
}

/// What the callers' handles tell the task without waiting, also when they are dropped. Each
/// handle and each waiting request sends a few of them at most, so what waits here is bounded by
/// the handles there are.
#[derive(Debug)]
enum Control {
    /// The caller took what one message of the TV brought on the stream.
    Taken(StreamId),
    /// The caller of the request is gone.
    Cancel(RequestId),
    /// The handle of the stream is gone, or the layer cannot deliver to it.
    Close(StreamId),
}

/// A handle to send requests on a [`Client`], from [`Client::requests`].
///
/// Clones share the client's request queue of [`REQUEST_QUEUE`]. A handle does not keep the
/// connection open: once it has ended, every request fails with the reason it ended for
/// ([`Error::Closed`] if the `Client` was closed or dropped).
#[derive(Debug, Clone)]
pub struct Requests {
    commands: mpsc::Sender<Command>,
    control: mpsc::UnboundedSender<Control>,
    /// The numbers of the requests of this connection; none is used twice.
    ids: Arc<AtomicU64>,
    /// The reason the connection ended, once it has.
    end: watch::Receiver<Option<Error>>,
    /// Whether the TV has `shell_v2`.
    separated: bool,
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Command")
            .field(&self.id)
            .field(&self.request)
            .finish()
    }
}

impl Requests {
    /// Whether the TV has `shell_v2`: the output and the error text of a command apart, an exit
    /// code, and standard input that can be closed. What a caller that needs them asks before it
    /// sends anything; the same as [`CommandOutput::separated`] and
    /// [`CommandStream::separated`] tell afterwards.
    #[must_use]
    pub fn separated(&self) -> bool {
        self.separated
    }

    /// Runs a short command on the TV and returns what it wrote and how it ended, within
    /// `limits` ([`CommandLimits::default`]: 256 KiB and 10 s).
    ///
    /// The command is passed to the TV's shell as it is; quote arguments with
    /// [`quote`](crate::quote). It gets no standard input. On a TV without `shell_v2` the output
    /// is combined and there is no exit code ([`CommandOutput::separated`]). Output over the
    /// limit ends the command, and the result says [cut](CommandOutput::cut).
    ///
    /// Dropping the future gives the command up: its stream is closed and its place is free.
    ///
    /// # Errors
    ///
    /// The connection stays open with each of them, unless it is the reason the connection
    /// ended for.
    /// - [`Error::NoAnswer`] if the command did not end within the limit's time; its stream is
    ///   closed.
    /// - [`Error::Busy`] if [`REQUEST_QUEUE`] requests wait or 8 streams are open.
    /// - [`Error::InvalidRequest`] for an empty command or limits over the maximum;
    ///   [`Error::BodyTooLong`] for a command longer than a message of the connection.
    /// - [`Error::StreamRefused`] if the TV refused to run it.
    pub async fn shell(
        &self,
        command: &str,
        limits: CommandLimits,
    ) -> Result<CommandOutput, Error> {
        let request = Request::Command {
            command: command.to_owned(),
            limits,
        };
        match self.request(request, true).await?.reply {
            Reply::CommandOutput(output) => Ok(output),
            other => Err(unexpected(&other)),
        }
    }

    /// Starts a long-running command and returns its stream once the TV started it: what the
    /// command writes is read from it as it arrives, and its standard input written to it.
    /// Dropping the [`CommandStream`] ends the command on the TV.
    ///
    /// Dropping the future gives the command up, also when the TV started it meanwhile.
    ///
    /// # Errors
    ///
    /// The connection stays open with each of them, unless it is the reason the connection
    /// ended for.
    /// - [`Error::NoAnswer`] if the TV did not start it within 10 s.
    /// - [`Error::Busy`], [`Error::InvalidRequest`], [`Error::BodyTooLong`] and
    ///   [`Error::StreamRefused`] as for [`Requests::shell`].
    pub async fn start(&self, command: &str) -> Result<CommandStream, Error> {
        let request = Request::StartCommand {
            command: command.to_owned(),
        };
        match self.request(request, true).await? {
            Answer {
                reply: Reply::CommandStarted { separated, .. },
                reader: Some(reader),
            } => Ok(CommandStream::new(reader, self.clone(), separated)),
            other => Err(unexpected(&other.reply)),
        }
    }

    /// Opens a stream to a destination on the TV, for example `shell:logcat`, and returns it
    /// once the TV opened it: a stream of bytes in both directions, as the destination defines
    /// them. For a command, [`Requests::start`] reads the packets of `shell_v2` for the caller.
    ///
    /// Dropping the future gives the stream up, also when the TV opened it meanwhile.
    ///
    /// # Errors
    ///
    /// The connection stays open with each of them, unless it is the reason the connection
    /// ended for.
    /// - [`Error::StreamRefused`] if the TV does not have the destination, or does not allow it.
    /// - [`Error::NoAnswer`] if the TV did not answer within 10 s.
    /// - [`Error::Busy`] if [`REQUEST_QUEUE`] requests wait or 8 streams are open.
    /// - [`Error::InvalidRequest`] for a destination with a zero byte; [`Error::BodyTooLong`]
    ///   for one longer than a message of the connection.
    pub async fn open(&self, destination: &str) -> Result<RawStream, Error> {
        let request = Request::Open {
            destination: destination.to_owned(),
        };
        match self.request(request, true).await? {
            Answer {
                reply: Reply::Opened(_),
                reader: Some(reader),
            } => Ok(RawStream::new(reader, self.clone())),
            other => Err(unexpected(&other.reply)),
        }
    }

    /// Writes a file of at most 1 MiB to `path` on the TV with the permission bits `mode`, for
    /// example `0o644`, and returns when the TV confirmed it (design D8). The path holds the
    /// earlier file or none unless the TV confirmed the new one, never a part of it.
    ///
    /// Dropping the future gives the write up; the path then holds the earlier file or none, or
    /// the whole new one if the TV was done already.
    ///
    /// # Errors
    ///
    /// The connection stays open with each of them, unless it is the reason the connection
    /// ended for.
    /// - [`Error::FileNotWritten`] if the TV did not write the file.
    /// - [`Error::NoAnswer`] if the TV did not confirm it within 30 s.
    /// - [`Error::NotSupported`] on a TV without `shell_v2`.
    /// - [`Error::InvalidRequest`] for a path with other characters than letters, digits, `.`,
    ///   `_`, `-` and `/`, permission bits over `0o7777` or content over 1 MiB.
    /// - [`Error::Busy`] if [`REQUEST_QUEUE`] requests wait or 8 streams are open.
    pub async fn write_file(
        &self,
        path: &str,
        mode: u32,
        content: impl Into<Bytes>,
    ) -> Result<(), Error> {
        let request = Request::WriteFile {
            path: path.to_owned(),
            mode,
            content: content.into(),
        };
        match self.request(request, true).await?.reply {
            Reply::FileWritten => Ok(()),
            other => Err(unexpected(&other)),
        }
    }

    /// Queues a request for the task and waits for its answer. With `cancel_on_drop`, a caller
    /// that stops waiting gives the request up.
    async fn request(&self, request: Request, cancel_on_drop: bool) -> Result<Answer, Error> {
        let id = self.ids.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = oneshot::channel();
        let command = Command {
            id,
            request,
            reply,
            cancel_on_drop,
        };
        self.commands
            .try_send(command)
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => Error::Busy("too many requests wait"),
                mpsc::error::TrySendError::Closed(_) => self.ended(),
            })?;
        let mut asked = Asked {
            answer,
            cancel: cancel_on_drop.then_some((id, &self.control)),
        };
        let result = (&mut asked.answer).await;
        asked.cancel = None;
        // Without an answer the task is gone, and with it the connection.
        result.unwrap_or_else(|_| Err(self.ended()))
    }

    /// Waits until the connection has ended and returns the reason: for a layer of the crate
    /// that holds a stream it does not read at the moment, and so does not see end.
    pub(crate) async fn connection_ended(&self) -> Error {
        end_reason(&self.end).await
    }

    /// The reason the connection ended for. The task tells it before it lets go of its
    /// channels; without one the task broke, which counts as a lost connection.
    fn ended(&self) -> Error {
        let reason = self.end.borrow().clone();
        reason.unwrap_or_else(|| Error::Lost(Box::new(Error::ConnectionClosed)))
    }

    /// Why a stream ended that the task let go of without telling: the reason the connection
    /// ended for, or the stream alone was closed.
    fn stream_ended(&self) -> Error {
        let reason = self.end.borrow().clone();
        reason.unwrap_or(Error::StreamClosed)
    }
}

/// A request that waits for its answer. Dropped before the answer came, it gives the request up.
struct Asked<'a> {
    answer: oneshot::Receiver<Result<Answer, Error>>,
    /// The request and where to say that its caller is gone; `None` once it is answered, and for
    /// a request that goes on without its caller.
    cancel: Option<(RequestId, &'a mpsc::UnboundedSender<Control>)>,
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        if let Some((id, control)) = self.cancel.take() {
            // Closed first: when the task learns of the cancel, it also sees that nobody waits,
            // should the request still be in its queue.
            self.answer.close();
            let _ = control.send(Control::Cancel(id));
        }
    }
}

/// An answer of another kind than its request asks for: a fault of the crate, not of the TV.
fn unexpected(reply: &Reply) -> Error {
    debug!(?reply, "an answer of the wrong kind");
    Error::InvalidRequest("an answer of the wrong kind")
}

/// A connection to a TV's ADB service. Dropping it ends the connection at once, as
/// [`Client::close`] does.
///
/// # Example
///
/// Authorise the key once, while the user is at the TV, then connect without the offer:
///
/// ```no_run
/// use std::time::Duration;
///
/// use adb_client::{Client, CommandLimits, Error, ErrorKind, Key, Options, PORT};
///
/// # async fn example() -> Result<(), Error> {
/// let key = Key::generate()?; // once; store `key.to_pkcs8_pem()` as a secret
///
/// // The setup: the TV shows its dialog, and the user has a minute to allow the key.
/// let options = Options::new(key.clone()).offer_key("remote@living-room", Duration::from_secs(60))?;
/// let client = Client::connect("192.168.1.20", PORT, options).await?;
/// client.close().await;
///
/// // Every later connection: the TV knows the key, nothing appears on its screen.
/// let client = match Client::connect("192.168.1.20", PORT, Options::new(key)).await {
///     Ok(client) => client,
///     Err(error) if error.kind() == ErrorKind::NotAuthorised => return Err(error), // ask the user
///     Err(error) => return Err(error), // retry with backoff
/// };
/// println!("{:?}", client.info().description.model);
///
/// let output = client.shell("getprop ro.build.version.release", CommandLimits::default()).await?;
/// println!("Android {}", String::from_utf8_lossy(&output.stdout).trim());
///
/// client.write_file("/data/local/tmp/helper.dex", 0o644, vec![0u8; 6000]).await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug)]
pub struct Client {
    requests: Requests,
    events: broadcast::Sender<ConnectionEvent>,
    info: ConnectionInfo,
    /// The reason the connection ended, once it has.
    end: watch::Receiver<Option<Error>>,
    /// Dropped with the client, or by [`Client::close`]: the task then ends the connection.
    stop: oneshot::Sender<()>,
}

impl Client {
    /// Connects to the ADB service of the TV at `host` and waits until the TV opened the
    /// connection: at once on a TV without authorisation, after its answer to the signature on
    /// one that knows the key, and after the user allowed the key on one that gets it offered
    /// ([`Options::offer_key`]).
    ///
    /// `port` is [`PORT`](crate::PORT) unless the TV listens elsewhere. Dropping the future
    /// closes whatever it opened.
    ///
    /// # Errors
    ///
    /// Each is the end of the attempt, with one of the kinds an owner acts on
    /// ([`Error::kind`]):
    /// - [`Error::Io`] or [`Error::Timeout`] if TCP was refused or not connected within
    ///   [`Options::connect_timeout`]; [`Error::Timeout`] if the TV did not answer the
    ///   connection message or the signature within 10 s; [`Error::ConnectionClosed`] if it
    ///   closed the connection instead; [`Error::AttemptFailed`] for a reason of the client
    ///   itself. All of the kind "connection failed".
    /// - [`Error::NotAuthorised`] if the TV does not know the key and it was not offered.
    /// - [`Error::NotConfirmed`] if the key was offered and the dialog on the TV not confirmed
    ///   within the offer's wait.
    /// - [`Error::TlsRequired`] if the TV offers wireless debugging only.
    /// - [`Error::Protocol`] if the TV broke the protocol.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # async fn example(key: adb_client::Key) -> Result<(), adb_client::Error> {
    /// use adb_client::{Client, Options, PORT};
    /// let client = Client::connect("192.168.1.20", PORT, Options::new(key)).await?;
    /// let info = client.info();
    /// println!("{:?}, authorised by {:?}", info.description.model, info.authorisation);
    /// # Ok(())
    /// # }
    /// ```
    pub async fn connect(host: &str, port: u16, options: Options) -> Result<Self, Error> {
        let connect = TcpStream::connect((host, port));
        let stream = establish(connect, options.connect_timeout).await?;
        debug!(host, port, "connected to the TV's ADB port");
        Self::over(stream, options).await
    }

    /// Starts the task on a connected socket and waits until the TV opened the connection.
    async fn over(stream: TcpStream, options: Options) -> Result<Self, Error> {
        let machine = AdbMachine::new(
            MachineOptions {
                offer: options.offer,
            },
            Instant::now().into_std(),
        );
        let (commands, command_rx) = mpsc::channel(REQUEST_QUEUE);
        let (control, control_rx) = mpsc::unbounded_channel();
        let (ready, ready_rx) = oneshot::channel();
        let (end_tx, end) = watch::channel(None);
        let (events, _) = broadcast::channel(EVENT_QUEUE);
        let (stop, stop_rx) = oneshot::channel();
        let ids = Arc::new(AtomicU64::new(1));
        let connection = Connection {
            machine,
            stream,
            key: options.key,
            commands: command_rx,
            control: control_rx,
            control_tx: control.clone(),
            ids: Arc::clone(&ids),
            pending: HashMap::new(),
            streams: HashMap::new(),
            signing: None,
            ready: Some(ready),
            events: events.clone(),
        };
        tokio::spawn(connection.drive(stop_rx, end_tx));
        // Dropping this future drops `stop`, and the task ends the connection.
        let Ok(info) = ready_rx.await else {
            // The task ended before the TV opened the connection: its end reason says why.
            return Err(end_reason(&end).await);
        };
        Ok(Self {
            requests: Requests {
                commands,
                control,
                ids,
                end: end.clone(),
                separated: info.description.has_feature(SHELL_V2),
            },
            events,
            info,
            end,
            stop,
        })
    }

    /// What the TV said when it opened the connection: its protocol version, the largest
    /// message, its properties and features, and how it was authorised.
    #[must_use]
    pub fn info(&self) -> &ConnectionInfo {
        &self.info
    }

    /// A receiver of what happens on the connection from now on without a request: the times
    /// of the liveness round trips. A receiver that falls more than 16 events behind loses the
    /// oldest.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # async fn example(client: adb_client::Client) {
    /// use adb_client::ConnectionEvent;
    /// let mut events = client.events();
    /// while let Ok(ConnectionEvent::RoundTrip(time)) = events.recv().await {
    ///     println!("the TV answered in {time:?}");
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn events(&self) -> broadcast::Receiver<ConnectionEvent> {
        self.events.subscribe()
    }

    /// A cloneable handle to send requests, while the owner of the `Client` waits on
    /// [`Client::closed`].
    #[must_use]
    pub fn requests(&self) -> Requests {
        self.requests.clone()
    }

    /// Runs a short command; see [`Requests::shell`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::shell`].
    ///
    /// # Example
    ///
    /// ```no_run
    /// # async fn example(client: adb_client::Client) -> Result<(), adb_client::Error> {
    /// use std::time::Duration;
    ///
    /// use adb_client::{CommandLimits, quote};
    /// let limits = CommandLimits { output: 64 * 1024, time: Duration::from_secs(3) };
    /// let command = format!("pm path {}", quote("com.netflix.ninja"));
    /// let output = client.shell(&command, limits).await?;
    /// if output.exit_code == Some(0) && !output.cut {
    ///     println!("{}", String::from_utf8_lossy(&output.stdout));
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn shell(
        &self,
        command: &str,
        limits: CommandLimits,
    ) -> Result<CommandOutput, Error> {
        self.requests.shell(command, limits).await
    }

    /// Starts a long-running command; see [`Requests::start`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::start`].
    ///
    /// # Example
    ///
    /// ```no_run
    /// # async fn example(client: adb_client::Client) -> Result<(), adb_client::Error> {
    /// use adb_client::{Channel, CommandEvent};
    /// let mut command = client.start("cat").await?;
    /// command.write("a line\n").await?;
    /// command.close_input().await?;
    /// while let Some(event) = command.recv().await? {
    ///     match event {
    ///         CommandEvent::Output { channel: Channel::Stdout, data } => println!("{} bytes", data.len()),
    ///         CommandEvent::Output { channel: Channel::Stderr, .. } => {}
    ///         CommandEvent::Exit(code) => println!("exit code {code}"),
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn start(&self, command: &str) -> Result<CommandStream, Error> {
        self.requests.start(command).await
    }

    /// Opens a stream to a destination on the TV; see [`Requests::open`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::open`].
    pub async fn open(&self, destination: &str) -> Result<RawStream, Error> {
        self.requests.open(destination).await
    }

    /// Writes a small file to the TV; see [`Requests::write_file`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::write_file`].
    pub async fn write_file(
        &self,
        path: &str,
        mode: u32,
        content: impl Into<Bytes>,
    ) -> Result<(), Error> {
        self.requests.write_file(path, mode, content).await
    }

    /// Waits until the connection ends and returns why: an error whose [`Error::kind`] tells
    /// the owner what to do. "Lost" and "protocol" for a connection the TV or the network
    /// ended.
    ///
    /// Cancel-safe: the reason stays with the client, and every call returns it.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # async fn example(client: adb_client::Client) {
    /// let reason = client.closed().await;
    /// println!("ended: {reason} ({:?})", reason.kind());
    /// # }
    /// ```
    pub async fn closed(&self) -> Error {
        end_reason(&self.end).await
    }

    /// Closes the connection and waits until it is closed. Every request that waits and every
    /// stream ends with [`Error::Closed`], which is not a failure. Nothing is sent to the TV:
    /// it ends the commands when the socket closes.
    pub async fn close(self) {
        let Self { stop, end, .. } = self;
        drop(stop);
        end_reason(&end).await;
    }
}

/// Makes the TCP connection within `limit` and turns off the delay of small writes.
async fn establish(
    connect: impl Future<Output = std::io::Result<TcpStream>>,
    limit: Duration,
) -> Result<TcpStream, Error> {
    let stream = tokio::time::timeout(limit, connect)
        .await
        .map_err(|_| Error::Timeout(limit, "connecting"))?
        .map_err(|error| io_error(&error))?;
    // A message is a few bytes, and its answer is awaited: it must not wait for more to send.
    stream.set_nodelay(true).map_err(|error| io_error(&error))?;
    Ok(stream)
}

/// An error of the socket, kept as its kind so the reason of an end stays comparable.
fn io_error(error: &std::io::Error) -> Error {
    Error::Io(error.kind())
}

/// Waits until the task has published why the connection ended. A task that ended without a
/// reason (it broke) counts as a lost connection.
async fn end_reason(end: &watch::Receiver<Option<Error>>) -> Error {
    let mut end = end.clone();
    let lost = || Error::Lost(Box::new(Error::ConnectionClosed));
    match end.wait_for(Option::is_some).await {
        Ok(reason) => reason.clone().unwrap_or_else(lost),
        Err(_) => lost(),
    }
}

/// A request the task handed to the core, and who waits for its answer.
struct Waiting {
    reply: oneshot::Sender<Result<Answer, Error>>,
    /// For a write on a stream: the stream, and when the layer gives the write up.
    write: Option<(StreamId, Instant)>,
}

/// A stream whose events go to a caller.
struct Delivery {
    batches: mpsc::Sender<Batch>,
    /// Why the layer ended the stream, told to its reader instead of the core's "cancelled".
    reason: Option<Error>,
}

/// The task's side of a connection: the socket, the core, and who waits for what.
struct Connection {
    machine: AdbMachine,
    stream: TcpStream,
    key: Arc<Key>,
    commands: mpsc::Receiver<Command>,
    control: mpsc::UnboundedReceiver<Control>,
    /// For the callers' ends of the streams the task makes, and for the streams it closes
    /// itself.
    control_tx: mpsc::UnboundedSender<Control>,
    ids: Arc<AtomicU64>,
    pending: HashMap<RequestId, Waiting>,
    streams: HashMap<StreamId, Delivery>,
    /// The signature of the TV's token, while it is being made.
    signing: Option<JoinHandle<Result<Vec<u8>, Error>>>,
    ready: Option<oneshot::Sender<ConnectionInfo>>,
    events: broadcast::Sender<ConnectionEvent>,
}

impl Connection {
    /// Runs the connection to its end and publishes the reason. The end comes from the core,
    /// or from `stop`: the client was closed or dropped, which ends the connection at once,
    /// whatever the task waits for.
    async fn drive(mut self, mut stop: oneshot::Receiver<()>, end: watch::Sender<Option<Error>>) {
        let ended = tokio::select! {
            biased;
            _ = &mut stop => None,
            reason = self.run() => Some(reason),
        };
        let reason = ended.unwrap_or_else(|| self.shutdown());
        // The core answered every request it knew; none is left without an answer all the same.
        for (_, waiting) in self.pending.drain() {
            let _ = waiting.reply.send(Err(reason.clone()));
        }
        // Before the channels are let go: who finds one closed finds the reason.
        end.send_replace(Some(reason));
    }

    /// The loop of the task: one input for the core at a time, then what the core asks for.
    async fn run(&mut self) -> Error {
        let mut buf = vec![0u8; READ_SIZE];
        // The connection message.
        let first = self.machine.handle(Input::Tick, now());
        if let Some(reason) = self.execute(first).await {
            return reason;
        }
        loop {
            let deadline = self.deadline();
            let woke = tokio::select! {
                read = self.stream.read(&mut buf) => Woke::Read(read),
                signature = signed(&mut self.signing) => Woke::Signed(signature),
                Some(control) = self.control.recv() => Woke::Control(control),
                Some(command) = self.commands.recv() => Woke::Command(command),
                () = sleep_until(deadline) => Woke::Time,
            };
            // Whatever is given to the core now would end the connection for its silence.
            if !matches!(woke, Woke::Read(_))
                && self.silence_is_over()
                && let Ok(read) = tokio::time::timeout(LAST_LOOK, self.stream.read(&mut buf)).await
            {
                let outputs = self.on_read(read, &buf);
                if let Some(reason) = self.execute(outputs).await {
                    return reason;
                }
            }
            let outputs = match woke {
                Woke::Read(read) => self.on_read(read, &buf),
                Woke::Signed(signature) => self.machine.handle(Input::Signature(signature), now()),
                Woke::Control(control) => self.on_control(control),
                Woke::Command(command) => self.on_command(command),
                Woke::Time => self.on_timer(),
            };
            if let Some(reason) = self.execute(outputs).await {
                return reason;
            }
        }
    }

    /// What a read of the socket brought into `buf`.
    fn on_read(&mut self, read: std::io::Result<usize>, buf: &[u8]) -> Vec<Output> {
        let input = match read {
            Ok(0) => Input::ConnectionEnded(Error::ConnectionClosed),
            Ok(n) => Input::Received(&buf[..n]),
            Err(error) => Input::ConnectionEnded(io_error(&error)),
        };
        self.machine.handle(input, now())
    }

    /// Whether nothing was read for so long that the open connection counts as lost.
    fn silence_is_over(&self) -> bool {
        self.machine.is_open() && now() >= self.machine.last_received() + IDLE_LIMIT
    }

    /// The client was closed or dropped: the core ends every request and every stream as
    /// closed by the caller. Nothing is written.
    fn shutdown(&mut self) -> Error {
        let outputs = self.machine.handle(Input::Shutdown, now());
        let (_, reason) = self.deliver(outputs);
        reason.unwrap_or(Error::Closed)
    }

    /// When the task has to act without an input: the core's deadline, or a write on a stream
    /// to give up.
    fn deadline(&self) -> Option<Instant> {
        let core = self.machine.deadline().map(Instant::from_std);
        let writes = self
            .pending
            .values()
            .filter_map(|waiting| waiting.write.map(|(_, deadline)| deadline));
        writes.chain(core).min()
    }

    /// A number for a request of the layer itself.
    fn next_id(&self) -> RequestId {
        self.ids.fetch_add(1, Ordering::Relaxed)
    }

    /// A request of a caller.
    fn on_command(&mut self, command: Command) -> Vec<Output> {
        let Command {
            id,
            request,
            reply,
            cancel_on_drop,
        } = command;
        // What the callers' handles told until now comes first: a request given up or a stream
        // closed before this request was made has left its place to it.
        let mut outputs = Vec::new();
        while let Ok(control) = self.control.try_recv() {
            outputs.extend(self.on_control(control));
        }
        if cancel_on_drop && reply.is_closed() {
            debug!(id, ?request, "a request whose caller is gone, not made");
            return outputs;
        }
        let write = match &request {
            // The core sets no time for these (design, Deviations): the layer does.
            Request::Write { stream, .. } | Request::CloseInput { stream } => {
                Some((*stream, Instant::now() + STREAM_WRITE_TIMEOUT))
            }
            _ => None,
        };
        self.pending.insert(id, Waiting { reply, write });
        outputs.extend(self.machine.handle(Input::Request(id, request), now()));
        outputs
    }

    /// What a handle of a caller told.
    fn on_control(&mut self, control: Control) -> Vec<Output> {
        match control {
            Control::Taken(stream) => self.machine.handle(Input::DataTaken(stream), now()),
            Control::Cancel(request) => {
                // Answered meanwhile, or never taken from the queue: nothing to give up. A
                // stream the answer opened is closed by the answer nobody took.
                if self.pending.remove(&request).is_none() {
                    return Vec::new();
                }
                debug!(request, "a request whose caller is gone is given up");
                let cancel = Request::Cancel { request };
                self.machine
                    .handle(Input::Request(self.next_id(), cancel), now())
            }
            Control::Close(stream) => {
                self.streams.remove(&stream);
                let close = Request::Close { stream };
                self.machine
                    .handle(Input::Request(self.next_id(), close), now())
            }
        }
    }

    /// The deadline has passed: the core's limits first, then the writes on streams the TV did
    /// not acknowledge in time.
    fn on_timer(&mut self) -> Vec<Output> {
        let mut outputs = self.machine.handle(Input::Tick, now());
        // A connection that ended just now answers its writes with its reason.
        if self.machine.has_ended() {
            return outputs;
        }
        let due = Instant::now();
        let late: Vec<(RequestId, StreamId)> = self
            .pending
            .iter()
            .filter_map(|(id, waiting)| match waiting.write {
                Some((stream, deadline)) if deadline <= due => Some((*id, stream)),
                _ => None,
            })
            .collect();
        for (request, stream) in late {
            let Some(waiting) = self.pending.remove(&request) else {
                continue;
            };
            debug!(%stream, request, "the TV did not acknowledge a write in time; its stream is closed");
            let error = Error::NoAnswer(STREAM_WRITE_TIMEOUT, "a write on a stream");
            // The stream ends with the write: what the TV took of it is not known. Its reader
            // is told why.
            if let Some(delivery) = self.streams.get_mut(&stream) {
                delivery.reason.get_or_insert_with(|| error.clone());
            }
            let _ = waiting.reply.send(Err(error));
            let cancel = Request::Cancel { request };
            let more = self
                .machine
                .handle(Input::Request(self.next_id(), cancel), now());
            outputs.extend(more);
        }
        outputs
    }

    /// Does what the core returned: hands out answers and events, then writes the messages, in
    /// order. Returns the reason if the connection ended.
    ///
    /// Answers and events are handed out before the first write is awaited, so none is lost
    /// when a write does not complete, or the task is stopped while it writes.
    async fn execute(&mut self, mut outputs: Vec<Output>) -> Option<Error> {
        loop {
            let (messages, reason) = self.deliver(outputs);
            if reason.is_some() {
                // Nothing is sent once the connection has ended.
                return reason;
            }
            let Err(error) = self.send(messages).await else {
                return None;
            };
            // The core ends the connection and tells everybody who waits; its outputs end with
            // the reason.
            outputs = self.machine.handle(Input::ConnectionEnded(error), now());
        }
    }

    /// Writes the messages in order, up to the first the socket does not take.
    async fn send(&mut self, messages: Vec<(&'static str, Vec<u8>)>) -> Result<(), Error> {
        for (kind, bytes) in messages {
            self.write(kind, &bytes).await?;
        }
        Ok(())
    }

    /// Hands out what the core returned for one input, without waiting: answers, events, the
    /// TV's answer to the connection message, a token to sign. Returns the messages to write
    /// and, if the connection ended, the reason.
    fn deliver(&mut self, outputs: Vec<Output>) -> (Vec<(&'static str, Vec<u8>)>, Option<Error>) {
        let mut messages = Vec::new();
        let mut batches: Vec<(StreamId, Batch)> = Vec::new();
        let mut reason = None;
        for output in outputs {
            match output {
                Output::Send { kind, bytes } => messages.push((kind, bytes)),
                Output::Sign(token) => self.sign(token),
                Output::Ready(info) => {
                    if let Some(ready) = self.ready.take() {
                        let _ = ready.send(info);
                    }
                }
                Output::Event(event) => self.on_event(event, &mut batches),
                Output::Result(id, result) => self.on_result(id, result),
                Output::Close(error) => reason = Some(error),
            }
        }
        // After the answers: the answer that opened a stream is handed out before its events.
        for (stream, batch) in batches {
            self.hand_out(stream, batch);
        }
        (messages, reason)
    }

    /// Signs the TV's token off the task: a signature takes some tens of milliseconds on a
    /// small CPU. The core gives it 10 s.
    fn sign(&mut self, token: Token) {
        let key = Arc::clone(&self.key);
        self.signing = Some(tokio::task::spawn_blocking(move || key.sign_token(&token)));
    }

    /// The answer to a request, for whoever waits for it.
    fn on_result(&mut self, id: RequestId, result: Result<Reply, Error>) {
        let answer = result.map(|reply| self.answer(reply));
        match self.pending.remove(&id) {
            // An answer nobody takes is dropped, and the stream it opened is closed with it.
            Some(waiting) => drop(waiting.reply.send(answer)),
            // A request that was given up, or one of the layer itself.
            None => trace!(id, "an answer nobody waits for"),
        }
    }

    /// The answer as the caller gets it: with its end of the stream, if the TV opened one.
    fn answer(&mut self, reply: Reply) -> Answer {
        let stream = match reply {
            Reply::Opened(stream) | Reply::CommandStarted { stream, .. } => Some(stream),
            _ => None,
        };
        let reader = stream.map(|stream| {
            let (batches, receiver) = mpsc::channel(STREAM_BACKLOG);
            let delivery = Delivery {
                batches,
                reason: None,
            };
            self.streams.insert(stream, delivery);
            Reader::new(stream, receiver, self.control_tx.clone())
        });
        Answer { reply, reader }
    }

    /// An event of the core: for the connection's receivers, or collected for its stream.
    fn on_event(&mut self, event: Event, batches: &mut Vec<(StreamId, Batch)>) {
        let (stream, item) = match event {
            Event::RoundTrip(time) => {
                // Nobody listening is fine.
                let _ = self.events.send(ConnectionEvent::RoundTrip(time));
                return;
            }
            // A stream of bytes has one channel.
            Event::Data { stream, data } => (stream, Item::Output(Channel::Stdout, data)),
            Event::Output {
                stream,
                channel,
                data,
            } => (stream, Item::Output(channel, data)),
            Event::Exit { stream, code } => (stream, Item::Exit(code)),
            Event::Closed { stream, error } => (stream, Item::Closed(error)),
        };
        let index = match batches.iter().position(|(s, _)| *s == stream) {
            Some(index) => index,
            None => {
                batches.push((stream, Batch::default()));
                batches.len() - 1
            }
        };
        batches[index].1.add(item);
    }

    /// Hands the events one message of the TV brought on `stream` to its reader, without
    /// waiting for it.
    fn hand_out(&mut self, stream: StreamId, mut batch: Batch) {
        let Some(delivery) = self.streams.get_mut(&stream) else {
            // The handle is gone and its close is on the way, or nobody ever had one.
            trace!(%stream, "events of a stream nobody reads");
            return;
        };
        let closed = batch.closed.is_some();
        if let Some(error) = &mut batch.closed
            && let Some(reason) = delivery.reason.take()
        {
            // The layer ended the stream; the core only knows that it was cancelled.
            *error = Some(reason);
        }
        match delivery.batches.try_send(batch) {
            Ok(()) => {}
            // The handle is gone; its close is on the way.
            Err(mpsc::error::TrySendError::Closed(_)) => {}
            // More than a TV that keeps the flow control can send to a caller that does not
            // read: the stream ends here, the connection stays.
            Err(mpsc::error::TrySendError::Full(_)) => {
                debug!(%stream, "more events than a stream keeps for its reader; closed");
                self.streams.remove(&stream);
                let _ = self.control_tx.send(Control::Close(stream));
                return;
            }
        }
        if closed {
            self.streams.remove(&stream);
        }
    }

    /// Writes one message, within [`WRITE_TIMEOUT`]. The core has logged it.
    async fn write(&mut self, kind: &'static str, bytes: &[u8]) -> Result<(), Error> {
        match tokio::time::timeout(WRITE_TIMEOUT, self.stream.write_all(bytes)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(io_error(&error)),
            Err(_) => {
                debug!(kind, len = bytes.len(), "the TV does not take a write");
                Err(Error::WriteStalled(WRITE_TIMEOUT))
            }
        }
    }
}

/// The signature that is being made, when it is ready; never, if none is.
async fn signed(
    signing: &mut Option<JoinHandle<Result<Vec<u8>, Error>>>,
) -> Result<Vec<u8>, Error> {
    let Some(task) = signing else {
        return std::future::pending().await;
    };
    let result = task.await;
    *signing = None;
    // A signature whose thread broke was not made.
    result.unwrap_or_else(|_| Err(KeyError::Signing.into()))
}

/// The time for the core, from the clock of the runtime.
fn now() -> std::time::Instant {
    Instant::now().into_std()
}

/// Sleeps until the deadline, or forever without one.
async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}
