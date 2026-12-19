//! The Tokio layer around the session core (design D1, D3, D8).
//!
//! [`Client::connect`] opens TLS, greets the SHIELD and returns once it answered with the access
//! level. A task then owns the connection: it feeds the core every read, executes what the core
//! asks for, sends the caller's requests and publishes events. It holds no protocol decision of
//! its own. Each message is one write, flushed before the next (design D3); a write the SHIELD
//! does not take within [`WRITE_TIMEOUT`] ends the connection as lost.
//!
//! The connection ends when the `Client` is dropped, when the SHIELD closes it, when nothing was
//! received for [`IDLE_TIMEOUT`], or for a protocol error; [`Client::closed`] tells why. The
//! client never reconnects (ADR 0003).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_rustls::client::TlsStream;
use tracing::{debug, trace};

use crate::core::session::{Input, Output, Reply, Request, RequestId, ShieldMachine};
use crate::tls::TlsInfo;
use crate::{Access, AppList, Error, Event, HostInfo, Identity, LaunchResult, tls};

pub use crate::core::session::{
    ANSWER_TIMEOUT, CONNECT_TIMEOUT, IDLE_TIMEOUT, MAX_APPS, ROUND_TRIP_INTERVAL, STEP_TIMEOUT,
};

/// How long the SHIELD may take to accept one write before the connection counts as lost.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// Requests waiting for the task; a request beyond is refused as busy.
pub const REQUEST_QUEUE: usize = 16;

/// Events kept for a receiver of [`Client::events`] that falls behind; older ones are dropped.
const EVENT_QUEUE: usize = 64;

/// Size of one read from the connection.
const READ_SIZE: usize = 16 * 1024;

/// How long closing waits for the SHIELD to take the TLS close message.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

/// How to connect.
#[derive(Debug, Clone)]
pub struct Options {
    /// The client's name, shown on the TV while pairing.
    pub client_name: String,
    /// The identity the SHIELD issued at pairing; `None` to connect without a client
    /// certificate, for example to pair.
    pub identity: Option<Identity>,
    /// Limit for connecting, the TLS handshake and the answer to the greeting together
    /// ([`CONNECT_TIMEOUT`] by default).
    pub timeout: Duration,
}

impl Options {
    /// Options for `client_name`, without an identity, with [`CONNECT_TIMEOUT`].
    #[must_use]
    pub fn new(client_name: impl Into<String>) -> Self {
        Self {
            client_name: client_name.into(),
            identity: None,
            timeout: CONNECT_TIMEOUT,
        }
    }

    /// The same options with `identity` as the client certificate.
    #[must_use]
    pub fn with_identity(mut self, identity: Identity) -> Self {
        self.identity = Some(identity);
        self
    }
}

/// What was learnt when the connection was established.
#[derive(Debug, Clone)]
pub struct ConnectionInfo {
    /// The SHIELD's answer to the greeting. A pairing changes the level afterwards; see
    /// [`Client::access`].
    pub access: Access,
    /// What the TLS handshake negotiated, with the fingerprint of the SHIELD's certificate.
    pub tls: TlsInfo,
}

/// A request for the task, with where to send the answer.
struct Command {
    request: Request,
    reply: oneshot::Sender<Result<Reply, Error>>,
}

/// A handle to send requests on a [`Client`], from [`Client::requests`].
///
/// Clones share the client's request queue of [`REQUEST_QUEUE`]. A handle does not keep the
/// connection open: once it has ended, or its `Client` was dropped, every request fails with
/// [`Error::Lost`].
#[derive(Debug, Clone)]
pub struct Requests {
    commands: mpsc::Sender<Command>,
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Command").field(&self.request).finish()
    }
}

impl Requests {
    /// Asks the SHIELD to show a pairing code on the TV; returns once it is shown. The code
    /// stays for 60 seconds; there is one code at a time for all clients of a SHIELD. Pass the
    /// code the user reads to [`Requests::send_code`].
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] while a pairing step waits; [`Error::Pairing`] if the SHIELD answers with a
    /// pairing result instead, or with [`PairingFailure::NoAnswer`](crate::PairingFailure) after
    /// [`STEP_TIMEOUT`], which closes the connection; [`Error::Lost`] if the connection has ended.
    pub async fn request_code(&self) -> Result<(), Error> {
        self.request(Request::RequestCode).await.map(|_| ())
    }

    /// Sends the code the user read, with the client identifier, and returns the identity the
    /// SHIELD issued. The connection is then authorised; later connections present the identity
    /// in [`Options::identity`].
    ///
    /// `client_id` identifies this client installation: a pairing under the same identifier
    /// replaces the earlier one. Create it once with [`crate::new_client_id`] and keep it.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidRequest`] for a code that is not six digits, an empty client identifier
    /// or when no code is shown; [`Error::Pairing`] with the SHIELD's result; after a wrong,
    /// expired or replaced code ([`PairingFailure::can_retry`](crate::PairingFailure::can_retry))
    /// ask for a new code on the same connection. [`Error::Lost`] if the connection has ended.
    pub async fn send_code(&self, code: &str, client_id: &str) -> Result<Identity, Error> {
        let request = Request::SendCode {
            code: code.to_owned(),
            client_id: client_id.to_owned(),
        };
        match self.request(request).await? {
            Reply::Paired(identity) => Ok(identity),
            other => Err(unexpected(&other)),
        }
    }

    /// Asks for the SHIELD's host information; allowed before pairing.
    ///
    /// # Errors
    ///
    /// [`Error::ServiceNotOffered`] if the SHIELD does not offer it; [`Error::NoAnswer`] after
    /// [`ANSWER_TIMEOUT`] (the connection stays); [`Error::Lost`] if the connection has ended.
    pub async fn host_info(&self) -> Result<HostInfo, Error> {
        match self.request(Request::HostInfo).await? {
            Reply::HostInfo(info) => Ok(info),
            other => Err(unexpected(&other)),
        }
    }

    /// Asks for the installed apps: each package once, at most [`MAX_APPS`].
    ///
    /// # Errors
    ///
    /// [`Error::NotAuthorized`] before pairing; [`Error::ServiceNotOffered`] if the SHIELD does
    /// not offer the apps service; [`Error::NoAnswer`] after [`ANSWER_TIMEOUT`], also when the
    /// SHIELD has no app to list (it then sends nothing; the connection stays);
    /// [`Error::Lost`] if the connection has ended.
    pub async fn apps(&self) -> Result<AppList, Error> {
        match self.request(Request::Apps).await? {
            Reply::Apps(list) => Ok(list),
            other => Err(unexpected(&other)),
        }
    }

    /// Starts the app with `package`, waking the SHIELD first, and returns the SHIELD's result.
    ///
    /// # Errors
    ///
    /// [`Error::NotAuthorized`] before pairing; [`Error::ServiceNotOffered`];
    /// [`Error::Busy`] while another launch waits; [`Error::NoAnswer`] after [`ANSWER_TIMEOUT`]
    /// (a late answer is dropped); [`Error::Lost`] if the connection has ended.
    pub async fn launch(&self, package: &str) -> Result<LaunchResult, Error> {
        match self.request(Request::Launch(package.to_owned())).await? {
            Reply::Launch(result) => Ok(result),
            other => Err(unexpected(&other)),
        }
    }

    /// Asks the SHIELD to forget the identity of this connection. The SHIELD does not answer,
    /// and the connection keeps its access level until it closes.
    ///
    /// # Errors
    ///
    /// [`Error::NoIdentity`] on a connection opened without an identity: nothing is sent, since
    /// the SHIELD may fail on it. [`Error::Lost`] if the connection has ended.
    pub async fn unpair(&self) -> Result<(), Error> {
        self.request(Request::Unpair).await.map(|_| ())
    }

    /// Queues a request for the task and waits for its answer.
    async fn request(&self, request: Request) -> Result<Reply, Error> {
        let (reply, answer) = oneshot::channel();
        self.commands
            .try_send(Command { request, reply })
            .map_err(|e| match e {
                mpsc::error::TrySendError::Full(_) => Error::Busy("too many requests wait"),
                mpsc::error::TrySendError::Closed(_) => {
                    Error::Lost(Box::new(Error::ConnectionClosed))
                }
            })?;
        answer
            .await
            .map_err(|_| Error::Lost(Box::new(Error::ConnectionClosed)))?
    }
}

fn unexpected(reply: &Reply) -> Error {
    Error::Protocol(format!("an answer of the wrong kind: {reply:?}"))
}

/// A connection to a SHIELD's remote service. Dropping it ends the connection at once;
/// [`Client::close`] closes it gracefully.
///
/// # Example
///
/// Pair once, then connect with the identity and list and launch apps:
///
/// ```no_run
/// use shield_remote::{Client, Options, PORT, new_client_id};
///
/// # async fn example(read_code: impl Fn() -> String) -> Result<(), shield_remote::Error> {
/// let client = Client::connect("192.168.1.20", PORT, Options::new("Living room remote")).await?;
/// println!("{}", client.host_info().await?.device_id);
///
/// let client_id = new_client_id()?; // store it with the identity
/// client.request_code().await?;
/// let identity = client.send_code(&read_code(), &client_id).await?;
/// client.close().await;
///
/// let options = Options::new("Living room remote").with_identity(identity);
/// let client = Client::connect("192.168.1.20", PORT, options).await?;
/// for app in client.apps().await?.apps {
///     println!("{} {}", app.package, app.name);
/// }
/// client.launch("com.netflix.ninja").await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug)]
pub struct Client {
    requests: Requests,
    events: broadcast::Sender<Event>,
    access: watch::Receiver<Access>,
    info: ConnectionInfo,
    /// The reason the connection ended, once it has.
    end: watch::Receiver<Option<Error>>,
    /// Asks the task to close the connection gracefully; taken by [`Client::close`].
    stop: Option<oneshot::Sender<()>>,
    task: JoinHandle<()>,
}

impl Client {
    /// Connects to the SHIELD at `host` and waits for its answer to the greeting.
    ///
    /// `port` is [`PORT`](crate::PORT) on a real SHIELD. `options.timeout` limits connecting,
    /// the TLS handshake and the answer together. Dropping the future closes whatever it opened.
    ///
    /// # Errors
    ///
    /// [`Error::NotPaired`] if the client presented an identity and the SHIELD no longer knows
    /// it; [`Error::Timeout`], [`Error::Io`], [`Error::Tls`] or [`Error::ConnectionClosed`] if
    /// the connection could not be established; [`Error::Identity`] if the identity cannot be
    /// used for TLS.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # async fn example() -> Result<(), shield_remote::Error> {
    /// use shield_remote::{Client, Options, PORT};
    /// let client = Client::connect("192.168.1.20", PORT, Options::new("Living room remote")).await?;
    /// println!("{} offers {}", client.info().access.device_name, client.info().access.services);
    /// println!("certificate {}", client.info().tls.fingerprint);
    /// # Ok(())
    /// # }
    /// ```
    pub async fn connect(host: &str, port: u16, options: Options) -> Result<Self, Error> {
        let unix_millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
            .unwrap_or_default();
        // The core's deadline covers connecting as well.
        let machine = ShieldMachine::new(
            crate::core::session::Options {
                client_name: options.client_name.clone(),
                has_identity: options.identity.is_some(),
                timeout: options.timeout,
            },
            Instant::now().into_std(),
            unix_millis,
        );
        let tls::Connection { stream, info: tls } =
            tls::connect(host, port, options.identity.as_ref(), options.timeout).await?;
        let (commands, command_rx) = mpsc::channel(REQUEST_QUEUE);
        let (ready_tx, ready_rx) = oneshot::channel();
        let (end_tx, end) = watch::channel(None);
        let (events, _) = broadcast::channel(EVENT_QUEUE);
        let (stop, stop_rx) = oneshot::channel();
        let (access_tx, access) = watch::channel(machine.access().clone());
        let sinks = Sinks {
            ready: Some(ready_tx),
            access: access_tx,
            events: events.clone(),
        };
        let task = tokio::spawn(async move {
            let reason = run(machine, stream, command_rx, stop_rx, sinks).await;
            end_tx.send_replace(Some(reason));
        });
        let Ok(answer) = ready_rx.await else {
            // The task ended before the SHIELD answered: its end reason says why.
            return Err(end_reason(&end).await);
        };
        Ok(Self {
            requests: Requests { commands },
            events,
            access,
            info: ConnectionInfo {
                access: answer,
                tls,
            },
            end,
            stop: Some(stop),
            task,
        })
    }

    /// What was learnt when the connection was established.
    #[must_use]
    pub fn info(&self) -> &ConnectionInfo {
        &self.info
    }

    /// The access level now, with the SHIELD's name and services: full after a successful
    /// pairing on this connection.
    #[must_use]
    pub fn access(&self) -> watch::Receiver<Access> {
        self.access.clone()
    }

    /// A receiver of what happens from now on: app reports, round-trip times, changes of the
    /// access level and the end of a shown code. Subscribe before the request whose events
    /// matter. A receiver that falls more than 64 events behind loses the oldest.
    #[must_use]
    ///
    /// # Example
    ///
    /// ```no_run
    /// # async fn example(client: shield_remote::Client) {
    /// use shield_remote::Event;
    /// let mut events = client.events();
    /// while let Ok(event) = events.recv().await {
    ///     match event {
    ///         Event::AppAdded(app) | Event::AppUpdated(app) => println!("{}", app.name),
    ///         Event::AppRemoved(package) => println!("removed {package}"),
    ///         _ => {}
    ///     }
    /// }
    /// # }
    /// ```
    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// A cloneable handle to send requests, while the owner of the `Client` waits on
    /// [`Client::closed`].
    #[must_use]
    pub fn requests(&self) -> Requests {
        self.requests.clone()
    }

    /// Asks the SHIELD to show a pairing code; see [`Requests::request_code`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::request_code`].
    ///
    /// # Example
    ///
    /// ```no_run
    /// # async fn example(client: shield_remote::Client, read_code: impl Fn() -> String)
    /// # -> Result<(), shield_remote::Error> {
    /// let client_id = shield_remote::new_client_id()?; // once per installation, kept
    /// client.request_code().await?;
    /// let identity = client.send_code(&read_code(), &client_id).await?;
    /// // Store both, and connect with `Options::with_identity` from now on.
    /// let (key_pem, certificate_pem) = (identity.private_key_pem(), identity.certificate_pem());
    /// # Ok(())
    /// # }
    /// ```
    pub async fn request_code(&self) -> Result<(), Error> {
        self.requests.request_code().await
    }

    /// Sends the code and returns the issued identity; see [`Requests::send_code`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::send_code`].
    pub async fn send_code(&self, code: &str, client_id: &str) -> Result<Identity, Error> {
        self.requests.send_code(code, client_id).await
    }

    /// Asks for host information; see [`Requests::host_info`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::host_info`].
    ///
    /// # Example
    ///
    /// ```no_run
    /// # async fn example(client: shield_remote::Client) -> Result<(), shield_remote::Error> {
    /// let info = client.host_info().await?;
    /// println!("{} at {}, device {}", info.device_name, info.address, info.device_id);
    /// # Ok(())
    /// # }
    /// ```
    pub async fn host_info(&self) -> Result<HostInfo, Error> {
        self.requests.host_info().await
    }

    /// Asks for the installed apps; see [`Requests::apps`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::apps`].
    ///
    /// # Example
    ///
    /// ```no_run
    /// # async fn example(client: shield_remote::Client) -> Result<(), shield_remote::Error> {
    /// for app in client.apps().await?.apps.iter().filter(|app| app.tv_app) {
    ///     println!("{}: {}", app.package, app.name);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn apps(&self) -> Result<AppList, Error> {
        self.requests.apps().await
    }

    /// Starts an app by its package; see [`Requests::launch`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::launch`].
    ///
    /// # Example
    ///
    /// ```no_run
    /// # async fn example(client: shield_remote::Client) -> Result<(), shield_remote::Error> {
    /// use shield_remote::LaunchResult;
    /// if client.launch("com.netflix.ninja").await? == LaunchResult::NoSuchApp {
    ///     println!("not installed");
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn launch(&self, package: &str) -> Result<LaunchResult, Error> {
        self.requests.launch(package).await
    }

    /// Asks the SHIELD to forget this connection's identity; see [`Requests::unpair`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::unpair`].
    pub async fn unpair(&self) -> Result<(), Error> {
        self.requests.unpair().await
    }

    /// Waits until the connection ends and returns why: an error whose
    /// [`Error::kind`] tells the owner what to do.
    ///
    /// Cancel-safe: the reason stays with the client, and every call returns it.
    pub async fn closed(&self) -> Error {
        end_reason(&self.end).await
    }

    /// Closes the connection gracefully and waits until it is closed: the messages already
    /// handed over are written and the SHIELD gets the TLS close message. Takes at most two
    /// seconds.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # async fn example(client: shield_remote::Client) {
    /// let requests = client.requests();
    /// tokio::select! {
    ///     reason = client.closed() => println!("ended: {reason} ({:?})", reason.kind()),
    ///     _ = requests.launch("com.netflix.ninja") => client.close().await,
    /// }
    /// # }
    /// ```
    pub async fn close(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let _ = tokio::time::timeout(2 * CLOSE_TIMEOUT, end_reason(&self.end)).await;
    }
}

impl Drop for Client {
    /// Ends the task, also while [`Requests`] handles are left.
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Waits until the task has published why the connection ended. A task that ended without a
/// reason (it panicked) counts as a closed connection.
async fn end_reason(end: &watch::Receiver<Option<Error>>) -> Error {
    let mut end = end.clone();
    match end.wait_for(Option::is_some).await {
        Ok(reason) => reason.clone().unwrap_or(Error::ConnectionClosed),
        Err(_) => Error::ConnectionClosed,
    }
}

/// Where the task puts what the core reports.
struct Sinks {
    ready: Option<oneshot::Sender<Access>>,
    access: watch::Sender<Access>,
    events: broadcast::Sender<Event>,
}

type Pending = HashMap<RequestId, oneshot::Sender<Result<Reply, Error>>>;

/// The task that owns the connection.
async fn run(
    mut machine: ShieldMachine,
    mut stream: TlsStream<TcpStream>,
    mut commands: mpsc::Receiver<Command>,
    mut stop: oneshot::Receiver<()>,
    mut sinks: Sinks,
) -> Error {
    let mut pending = Pending::new();
    let mut next_id: RequestId = 0;
    let mut buf = vec![0u8; READ_SIZE];
    let mut stop_open = true;
    let mut outputs = machine.handle(Input::Tick, Instant::now().into_std());

    loop {
        for output in outputs.drain(..) {
            match output {
                Output::Send { kind, bytes } => {
                    trace!(sent = kind, bytes = bytes.len(), "shield");
                    if let Some(error) = write(&mut stream, &bytes).await {
                        let more = machine
                            .handle(Input::ConnectionEnded(error), Instant::now().into_std());
                        return finish(more, &mut pending, &mut sinks, stream).await;
                    }
                }
                Output::Close(reason) => {
                    debug!(%reason, "the SHIELD connection ended");
                    fail_pending(&mut pending);
                    close(stream).await;
                    return reason;
                }
                other => deliver(other, &mut pending, &mut sinks),
            }
        }

        let deadline = machine.deadline().map(Instant::from_std);
        let input = tokio::select! {
            read = stream.read(&mut buf) => match read {
                Ok(0) => Input::ConnectionEnded(Error::ConnectionClosed),
                Ok(n) => Input::Received(buf[..n].to_vec()),
                Err(e) => Input::ConnectionEnded(Error::from_io(e)),
            },
            command = commands.recv() => match command {
                Some(Command { request, reply }) => {
                    next_id += 1;
                    pending.insert(next_id, reply);
                    Input::Request(next_id, request)
                }
                // Unreachable while the `Client` lives, and dropping it aborts the task.
                None => Input::ConnectionEnded(Error::ConnectionClosed),
            },
            () = sleep_until(deadline) => Input::Tick,
            stopped = &mut stop, if stop_open => match stopped {
                Ok(()) => {
                    debug!("closing the SHIELD connection");
                    fail_pending(&mut pending);
                    close_gracefully(stream, &mut buf).await;
                    return Error::ConnectionClosed;
                }
                Err(_) => {
                    stop_open = false;
                    continue;
                }
            },
        };
        outputs = machine.handle(input, Instant::now().into_std());
    }
}

/// Writes one message with one write and flushes it, within [`WRITE_TIMEOUT`].
async fn write(stream: &mut TlsStream<TcpStream>, bytes: &[u8]) -> Option<Error> {
    let write = async {
        stream.write_all(bytes).await?;
        stream.flush().await
    };
    match tokio::time::timeout(WRITE_TIMEOUT, write).await {
        Ok(Ok(())) => None,
        Ok(Err(e)) => Some(Error::from_io(e)),
        Err(_) => Some(Error::WriteStalled(WRITE_TIMEOUT)),
    }
}

/// Hands an answer, the access level or an event to whoever waits for it.
fn deliver(output: Output, pending: &mut Pending, sinks: &mut Sinks) {
    match output {
        Output::Ready(access) => {
            sinks.access.send_replace(access.clone());
            if let Some(ready) = sinks.ready.take() {
                let _ = ready.send(access);
            }
        }
        Output::Event(event) => {
            if let Event::AccessLevel(access) = &event {
                sinks.access.send_replace(access.clone());
            }
            // Nobody listening is fine.
            let _ = sinks.events.send(event);
        }
        Output::Result(id, result) => {
            if let Some(reply) = pending.remove(&id) {
                let _ = reply.send(result);
            }
        }
        Output::Send { .. } | Output::Close(_) => {}
    }
}

/// Executes the outputs after the connection failed: answers, events and the reason the core
/// gives. Nothing is written any more.
async fn finish(
    outputs: Vec<Output>,
    pending: &mut Pending,
    sinks: &mut Sinks,
    stream: TlsStream<TcpStream>,
) -> Error {
    let mut reason = Error::ConnectionClosed;
    for output in outputs {
        match output {
            Output::Close(error) => reason = error,
            other => deliver(other, pending, sinks),
        }
    }
    fail_pending(pending);
    close(stream).await;
    reason
}

/// Answers requests the core did not answer before the end.
fn fail_pending(pending: &mut Pending) {
    for (_, reply) in pending.drain() {
        let _ = reply.send(Err(Error::Lost(Box::new(Error::ConnectionClosed))));
    }
}

/// Closes the connection: a graceful TLS close if the SHIELD takes it within
/// [`CLOSE_TIMEOUT`], else the connection is dropped.
async fn close(mut stream: TlsStream<TcpStream>) {
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, stream.shutdown()).await;
}

/// Closes the connection on request of the client: the TLS close message, then whatever the
/// SHIELD still sends is read and dropped until it closes its side, each within
/// [`CLOSE_TIMEOUT`].
async fn close_gracefully(mut stream: TlsStream<TcpStream>, buf: &mut [u8]) {
    if tokio::time::timeout(CLOSE_TIMEOUT, stream.shutdown())
        .await
        .is_err()
    {
        return;
    }
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, async {
        while let Ok(n) = stream.read(buf).await {
            if n == 0 {
                break;
            }
        }
    })
    .await;
}

/// Sleeps until the deadline, or forever without one.
async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}
