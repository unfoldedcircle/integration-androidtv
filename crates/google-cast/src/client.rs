//! The Tokio layer: one task per connection that executes the core (design D11).
//!
//! The task owns the stream, the frame decoder, one sleep until the core's deadline and the
//! receivers of the caller's commands. It holds no policy of its own: every decision is the
//! core's ([`crate::core::Machine`]).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Instant;

use rustls::ClientConfig;
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot, watch};

use crate::core::{CastState, Input, Machine, Options, Output, Request, RequestId};
use crate::framing::FrameDecoder;
use crate::{CLOSE_TIMEOUT, COMMAND_QUEUE, Error, WRITE_TIMEOUT};

/// How many bytes one read takes at most.
const READ_SIZE: usize = 8 * 1024;

/// A request of the caller and where its answer goes.
struct Command {
    request: Request,
    reply: oneshot::Sender<Result<(), Error>>,
}

/// One open Cast connection.
///
/// Dropping it closes the connection as [`Client::close`] does, without waiting.
#[derive(Debug)]
pub struct Client {
    commands: mpsc::Sender<Command>,
    close: Option<oneshot::Sender<()>>,
    state: watch::Receiver<CastState>,
    end: watch::Receiver<Option<Error>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Command").field(&self.request).finish()
    }
}

impl Client {
    /// Connects to the Cast receiver at `address:port` over TLS with `tls`, and returns when the
    /// receiver has sent its first status.
    ///
    /// The configuration is the caller's: this crate chooses no crypto provider (design D5). The
    /// driver passes `androidtv_remote::tls::config_without_identity()`. No server name is sent:
    /// the address is an IP address.
    ///
    /// # Errors
    ///
    /// An error of kind [`crate::ErrorKind::Unreachable`] when TCP, TLS or the first status do
    /// not succeed within [`Options::connect_timeout`].
    pub async fn connect(
        address: IpAddr,
        port: u16,
        tls: Arc<ClientConfig>,
        options: Options,
    ) -> Result<Self, Error> {
        let started = now();
        let limit = options.connect_timeout;
        let open = async {
            let tcp = TcpStream::connect(SocketAddr::new(address, port))
                .await
                .map_err(|e| Error::Io(Arc::new(e)))?;
            tcp.set_nodelay(true).map_err(|e| Error::Io(Arc::new(e)))?;
            tokio_rustls::TlsConnector::from(tls)
                .connect(ServerName::IpAddress(address.into()), tcp)
                .await
                .map_err(Error::from_io)
        };
        let stream = tokio::time::timeout(limit, open)
            .await
            .map_err(|_| Error::ConnectTimeout(limit))??;
        Self::start(stream, Machine::new(options, started)).await
    }

    /// Starts a Cast connection over a stream that is already established, for example a
    /// TLS stream opened by the caller or an in-memory stream in a test, and returns when the
    /// receiver has sent its first status. The connect limit counts from this call.
    ///
    /// # Errors
    ///
    /// As [`Client::connect`], for the part after the stream.
    pub async fn over<S>(stream: S, options: Options) -> Result<Self, Error>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let machine = Machine::new(options, now());
        Self::start(stream, machine).await
    }

    async fn start<S>(stream: S, machine: Machine) -> Result<Self, Error>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let (commands, command_rx) = mpsc::channel(COMMAND_QUEUE);
        let (close, close_rx) = oneshot::channel();
        let (state_tx, state) = watch::channel(CastState::default());
        let (end_tx, end) = watch::channel(None);
        let (ready_tx, ready_rx) = oneshot::channel();
        let task = Task {
            stream,
            machine,
            decoder: FrameDecoder::new(),
            pending: HashMap::new(),
            next_id: 0,
            state: state_tx,
            end: end_tx,
            ready: Some(ready_tx),
        };
        let handle = tokio::spawn(task.run(command_rx, close_rx));
        match ready_rx.await {
            Ok(Ok(())) => Ok(Self {
                commands,
                close: Some(close),
                state,
                end,
                task: Some(handle),
            }),
            Ok(Err(error)) => Err(error),
            // The task ended without a word: only a panic does that.
            Err(_) => Err(Error::ConnectionClosed),
        }
    }

    /// The receiver and media status: the latest snapshot, never a queue (design D11).
    #[must_use]
    pub fn state(&self) -> watch::Receiver<CastState> {
        self.state.clone()
    }

    /// Seeks the followed app to `position` seconds; the playback state stays as it is.
    ///
    /// # Errors
    ///
    /// [`Error::NoMediaSession`] when nothing plays, [`Error::InvalidRequest`] for a position
    /// that is negative or not finite, [`Error::Refused`], [`Error::Timeout`], or the end reason.
    pub async fn seek(&self, position: f64) -> Result<(), Error> {
        self.request(Request::Seek(position)).await
    }

    /// Sets the volume of the receiver to `level`, from 0 to 1; a level outside is limited.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidRequest`] for a level that is not finite, [`Error::Refused`],
    /// [`Error::Timeout`], or the end reason.
    pub async fn set_volume(&self, level: f64) -> Result<(), Error> {
        self.request(Request::SetVolume(level)).await
    }

    /// Mutes or unmutes the receiver.
    ///
    /// # Errors
    ///
    /// [`Error::Refused`], [`Error::Timeout`], or the end reason.
    pub async fn set_muted(&self, muted: bool) -> Result<(), Error> {
        self.request(Request::SetMuted(muted)).await
    }

    /// Asks the receiver and the followed app for their status again.
    ///
    /// # Errors
    ///
    /// [`Error::Timeout`], or the end reason.
    pub async fn refresh(&self) -> Result<(), Error> {
        self.request(Request::Refresh).await
    }

    /// Waits until the connection has ended, and returns why.
    pub async fn closed(&self) -> Error {
        let mut end = self.end.clone();
        match end.wait_for(Option::is_some).await {
            Ok(reason) => reason.clone().unwrap_or(Error::Closed),
            Err(_) => Error::Closed,
        }
    }

    /// Closes the connection: CLOSE to every open virtual connection, then the TLS close, within
    /// [`CLOSE_TIMEOUT`]; after that the stream is dropped.
    pub async fn close(mut self) {
        if let Some(close) = self.close.take() {
            let _ = close.send(());
        }
        if let Some(task) = self.task.take() {
            // The task bounds the close itself; this is a margin for a busy runtime.
            let _ = tokio::time::timeout(CLOSE_TIMEOUT * 2, task).await;
        }
    }

    async fn request(&self, request: Request) -> Result<(), Error> {
        let (reply, answer) = oneshot::channel();
        if self
            .commands
            .send(Command { request, reply })
            .await
            .is_err()
        {
            return Err(self.reason());
        }
        answer.await.unwrap_or_else(|_| Err(self.reason()))
    }

    /// The end reason, once the task has ended.
    fn reason(&self) -> Error {
        self.end.borrow().clone().unwrap_or(Error::Closed)
    }
}

/// The task of one connection.
struct Task<S> {
    stream: S,
    machine: Machine,
    decoder: FrameDecoder,
    pending: HashMap<RequestId, oneshot::Sender<Result<(), Error>>>,
    next_id: RequestId,
    state: watch::Sender<CastState>,
    end: watch::Sender<Option<Error>>,
    ready: Option<oneshot::Sender<Result<(), Error>>>,
}

/// What woke the task.
enum Event {
    Read(std::io::Result<usize>),
    Command(Option<Command>),
    Close,
    Deadline,
}

impl<S> Task<S>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    async fn run(
        mut self,
        mut commands: mpsc::Receiver<Command>,
        mut close: oneshot::Receiver<()>,
    ) {
        let mut closing = false;
        let mut commands_open = true;
        let mut buf = vec![0u8; READ_SIZE];
        let done = self.step(Input::Connected).await;
        if done {
            return;
        }
        loop {
            let deadline = self.machine.deadline();
            let take = commands_open
                && self.machine.is_ready()
                && self.machine.pending_requests() < COMMAND_QUEUE;
            let event = tokio::select! {
                read = self.stream.read(&mut buf) => Event::Read(read),
                command = commands.recv(), if take => Event::Command(command),
                _ = &mut close, if !closing => Event::Close,
                () = sleep_until(deadline) => Event::Deadline,
            };
            let done = match event {
                Event::Read(Ok(0)) => self.step(Input::Ended(Error::ConnectionClosed)).await,
                Event::Read(Ok(n)) => match self.decoder.decode(&buf[..n]) {
                    Ok(frames) => {
                        let mut done = false;
                        for frame in frames {
                            done = self.step(Input::Frame(frame)).await;
                            if done {
                                break;
                            }
                        }
                        done
                    }
                    Err(error) => self.step(Input::Ended(error)).await,
                },
                Event::Read(Err(error)) => self.step(Input::Ended(Error::from_io(error))).await,
                Event::Command(Some(command)) => {
                    self.next_id += 1;
                    let id = self.next_id;
                    self.pending.insert(id, command.reply);
                    self.step(Input::Request(id, command.request)).await
                }
                // The client was dropped: close as `close()` does. A dropped close sender is the
                // same.
                Event::Command(None) => {
                    commands_open = false;
                    closing = true;
                    self.close().await
                }
                Event::Close => {
                    closing = true;
                    self.close().await
                }
                Event::Deadline => self.step(Input::Tick).await,
            };
            if done {
                return;
            }
        }
    }

    /// Hands one input to the core and executes its outputs. Returns whether the connection
    /// ended.
    async fn step(&mut self, input: Input) -> bool {
        let mut outputs: std::collections::VecDeque<Output> =
            self.machine.handle(input, now()).into();
        // After a failed write the stream is dead: nothing more is written to it.
        let mut broken = false;
        while let Some(output) = outputs.pop_front() {
            match output {
                Output::Send(frame) => {
                    if broken {
                        continue;
                    }
                    tracing::trace!(bytes = frame.len(), "cast: send");
                    let written = tokio::time::timeout(WRITE_TIMEOUT, async {
                        self.stream.write_all(&frame).await?;
                        self.stream.flush().await
                    })
                    .await;
                    let failure = match written {
                        Ok(Ok(())) => None,
                        Ok(Err(error)) => Some(Error::from_io(error)),
                        Err(_) => Some(Error::WriteStalled(WRITE_TIMEOUT)),
                    };
                    if let Some(error) = failure {
                        broken = true;
                        // The outputs still queued stay: an end the core already returned is
                        // among them, and the core answers nothing more then. Otherwise the
                        // core's answer to the failure, its replies and its end, follows them.
                        outputs.extend(self.machine.handle(Input::Ended(error), now()));
                    }
                }
                Output::State(state) => {
                    self.state.send_replace(state);
                }
                Output::Ready => {
                    if let Some(ready) = self.ready.take() {
                        let _ = ready.send(Ok(()));
                    }
                }
                Output::Reply(id, result) => {
                    if let Some(reply) = self.pending.remove(&id) {
                        let _ = reply.send(result);
                    }
                }
                Output::End(reason) => {
                    tracing::debug!(reason = %reason, "cast: connection ended");
                    if let Some(ready) = self.ready.take() {
                        let _ = ready.send(Err(reason.clone()));
                    }
                    for (_, reply) in self.pending.drain() {
                        let _ = reply.send(Err(reason.clone()));
                    }
                    self.end.send_replace(Some(reason));
                    let _ = tokio::time::timeout(CLOSE_TIMEOUT, self.stream.shutdown()).await;
                    return true;
                }
            }
        }
        false
    }

    /// Closes the connection within [`CLOSE_TIMEOUT`]: the core's CLOSE messages and the TLS
    /// close. Past the limit the stream is dropped with the task.
    async fn close(&mut self) -> bool {
        if tokio::time::timeout(CLOSE_TIMEOUT, self.step(Input::Close))
            .await
            .is_err()
        {
            let reason = Error::Closed;
            for (_, reply) in self.pending.drain() {
                let _ = reply.send(Err(reason.clone()));
            }
            self.end.send_replace(Some(reason));
        }
        true
    }
}

/// The current time on Tokio's clock, so tests with paused time drive the core.
fn now() -> Instant {
    tokio::time::Instant::now().into_std()
}

async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline.into()).await,
        None => std::future::pending().await,
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // The task closes by itself when the close sender goes; it is not aborted, so the
        // CLOSE messages still go out within the limit.
        self.close.take();
    }
}
