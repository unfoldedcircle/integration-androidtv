//! Pairing with an Android TV: the Tokio layer around the pairing core (design D4, D10 of the
//! change protocol-crate).
//!
//! Pairing has two steps with the user in between:
//!
//! 1. [`Pairing::start`] connects to the pairing service and runs the exchange until the TV shows
//!    a six-character hexadecimal code.
//! 2. [`Pairing::finish`] sends the secret derived from the code and both keys. The TV then
//!    trusts the client identity. A mistyped code is refused locally and nothing is sent, so
//!    `finish` can be called again with the corrected code on the same connection.
//!
//! A task owns the connection from start to end. It reads while the code is shown, so a TV that
//! closes the connection (the user dismissed the dialog) ends the pairing at once, and the next
//! `finish` returns [`Error::ConnectionClosed`]. Dropping the [`Pairing`] ends the task and
//! closes the connection.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use tokio_rustls::client::TlsStream;
use tracing::debug;

use crate::core::pairing::{Input, Machine, Output};
use crate::device_cert::RsaPublicKey;
use crate::framing::FrameDecoder;
use crate::tls::TlsInfo;
use crate::{DeviceCertificate, Error, Identity, tls};

pub use crate::core::pairing::STEP_TIMEOUT;

/// How long the TV may take to accept one write before the connection counts as dead.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// Size of one read from the connection.
const READ_SIZE: usize = 8 * 1024;

/// A pairing in progress: the TV shows the code and waits for [`Pairing::finish`].
pub struct Pairing {
    commands: mpsc::Sender<Finish>,
    client_key: RsaPublicKey,
    device: DeviceCertificate,
    tls: TlsInfo,
}

/// Prints the TV and nothing of the exchange (design D11).
impl fmt::Debug for Pairing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pairing")
            .field("device", &self.device.name)
            .finish_non_exhaustive()
    }
}

/// A code for the task, with where to send the outcome.
struct Finish {
    code: String,
    reply: oneshot::Sender<Result<(), Error>>,
}

impl Pairing {
    /// Starts pairing with the TV at `host`. On success the TV shows the pairing code.
    ///
    /// `port` is [`PAIRING_PORT`](crate::PAIRING_PORT) on a real TV. `client_name` is shown on
    /// the TV. `timeout` limits connecting; each protocol step has [`STEP_TIMEOUT`].
    ///
    /// # Errors
    ///
    /// The errors of [`tls::connect`], [`Error::Timeout`] if the TV stops answering,
    /// [`Error::PairingRejected`] if it answers with an error status, [`Error::Protocol`] if it
    /// answers with something else than the protocol expects, and [`Error::ConnectionClosed`] if
    /// it closes the connection.
    pub async fn start(
        host: &str,
        port: u16,
        identity: &Identity,
        client_name: &str,
        timeout: Duration,
    ) -> Result<Self, Error> {
        let connection = tls::connect(host, port, identity, timeout).await?;
        let device = DeviceCertificate::parse(&connection.info.certificate)?;
        let client_key = identity.public_key().clone();
        let (machine, outputs) = Machine::new(
            client_name,
            client_key.clone(),
            device.public_key.clone(),
            Instant::now().into_std(),
        );
        let (commands, command_rx) = mpsc::channel(1);
        let (shown, shown_rx) = oneshot::channel();
        tokio::spawn(run(machine, outputs, connection.stream, command_rx, shown));
        shown_rx.await.map_err(|_| Error::ConnectionClosed)??;
        Ok(Self {
            commands,
            client_key,
            device,
            tls: connection.info,
        })
    }

    /// The TV being paired, as its certificate describes it.
    #[must_use]
    pub fn device(&self) -> &DeviceCertificate {
        &self.device
    }

    /// What the TLS handshake of the pairing connection negotiated.
    #[must_use]
    pub fn tls(&self) -> &TlsInfo {
        &self.tls
    }

    /// Checks a code without sending anything: its format, and its checksum against the keys of
    /// this pairing.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidCode`] with the reason.
    pub fn check_code(&self, code: &str) -> Result<(), Error> {
        crate::core::pairing::check_code(&self.client_key, &self.device.public_key, code)
    }

    /// Finishes pairing with the `code` the TV shows and returns the paired TV.
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidCode`] if the code is not six hexadecimal characters or was mistyped:
    ///   nothing was sent, the TV still shows the code, and `finish` can be called again.
    /// - [`Error::PairingRejected`] if the TV refuses the secret, [`Error::Timeout`] if it does
    ///   not answer, [`Error::ConnectionClosed`] if the pairing ended before, for example because
    ///   the user dismissed the dialog on the TV.
    pub async fn finish(&mut self, code: &str) -> Result<DeviceCertificate, Error> {
        let (reply, outcome) = oneshot::channel();
        let finish = Finish {
            code: code.to_owned(),
            reply,
        };
        self.commands
            .send(finish)
            .await
            .map_err(|_| Error::ConnectionClosed)?;
        outcome.await.map_err(|_| Error::ConnectionClosed)??;
        Ok(self.device.clone())
    }
}

/// The task that owns the pairing connection: executes the core's outputs and feeds it what
/// happens. Holds no protocol decision of its own.
async fn run(
    mut machine: Machine,
    first: Vec<Output>,
    mut stream: TlsStream<TcpStream>,
    mut commands: mpsc::Receiver<Finish>,
    shown: oneshot::Sender<Result<(), Error>>,
) {
    let mut shown = Some(shown);
    let mut pending: Option<oneshot::Sender<Result<(), Error>>> = None;
    let mut decoder = FrameDecoder::new();
    let mut buf = vec![0u8; READ_SIZE];
    let mut outputs = first;

    loop {
        // Execute what the core asked for, in order.
        let mut ended = false;
        for output in outputs.drain(..) {
            match output {
                Output::Send { kind, bytes } => {
                    debug!(sent = kind, bytes = bytes.len(), "pairing");
                    let write = tokio::time::timeout(WRITE_TIMEOUT, stream.write_all(&bytes));
                    let error = match write.await {
                        Ok(Ok(())) => continue,
                        Ok(Err(e)) => Error::from_io(e),
                        Err(_) => Error::WriteStalled(WRITE_TIMEOUT),
                    };
                    finish_with(&mut shown, &mut pending, Err(error));
                    ended = true;
                    break;
                }
                Output::CodeShown => {
                    if let Some(shown) = shown.take() {
                        let _ = shown.send(Ok(()));
                    }
                }
                Output::CodeRejected(error) => {
                    if let Some(reply) = pending.take() {
                        let _ = reply.send(Err(error));
                    }
                }
                Output::Paired => {
                    finish_with(&mut shown, &mut pending, Ok(()));
                    ended = true;
                }
                Output::Failed(error) => {
                    debug!(%error, "pairing ended");
                    finish_with(&mut shown, &mut pending, Err(error));
                    ended = true;
                }
            }
        }
        if ended {
            close(stream).await;
            return;
        }

        let deadline = machine.deadline().map(Instant::from_std);
        let input = tokio::select! {
            read = stream.read(&mut buf) => match read {
                Ok(0) => Input::Closed,
                Ok(n) => match decoder.decode(&buf[..n]) {
                    Ok(frames) => {
                        let now = Instant::now().into_std();
                        outputs = frames
                            .into_iter()
                            .flat_map(|frame| machine.handle(Input::Frame(frame), now))
                            .collect();
                        continue;
                    }
                    Err(error) => {
                        finish_with(&mut shown, &mut pending, Err(error));
                        close(stream).await;
                        return;
                    }
                },
                Err(e) => {
                    debug!(error = %Error::from_io(e), "pairing connection failed");
                    Input::Closed
                }
            },
            command = commands.recv() => match command {
                Some(Finish { code, reply }) => {
                    pending = Some(reply);
                    Input::Code(code)
                }
                // The Pairing was dropped: close the connection.
                None => {
                    close(stream).await;
                    return;
                }
            },
            () = sleep_until(deadline) => Input::Tick,
        };
        outputs = machine.handle(input, Instant::now().into_std());
    }
}

/// Answers whoever waits: the start while the code is not shown yet, else the pending finish.
fn finish_with(
    shown: &mut Option<oneshot::Sender<Result<(), Error>>>,
    pending: &mut Option<oneshot::Sender<Result<(), Error>>>,
    result: Result<(), Error>,
) {
    if let Some(shown) = shown.take() {
        let _ = shown.send(result);
    } else if let Some(reply) = pending.take() {
        let _ = reply.send(result);
    }
}

/// How long closing waits for the TV to take the TLS close message. A TV that stopped reading
/// would otherwise keep the task forever; after the limit the connection is simply dropped.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

/// Closes the connection: a graceful TLS close if the TV takes it within [`CLOSE_TIMEOUT`], else
/// the connection is dropped.
async fn close(mut stream: TlsStream<TcpStream>) {
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, stream.shutdown()).await;
}

/// Sleeps until the deadline, or forever without one.
async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}
