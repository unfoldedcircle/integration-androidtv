//! A TV that serves by itself: the remote service and the pairing port.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use androidtv_remote::DeviceCertificate;
use androidtv_remote::device_cert::RsaPublicKey;
use androidtv_remote::proto::polo::outer_message::Status;
use androidtv_remote::proto::polo::{
    ConfigurationAck, Options as PoloOptions, OuterMessage, PairingRequestAck, SecretAck,
};
use androidtv_remote::proto::remote::{
    RemoteAppInfo, RemoteConfigure, RemoteDeviceInfo, RemoteImeKeyInject, RemoteMessage,
    RemotePingRequest, RemoteSetActive, RemoteSetVolumeLevel, RemoteStart,
};
use androidtv_remote::session::Volume;
use rustls::pki_types::CertificateDer;
use sha2::{Digest, Sha256};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::Instant;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

use crate::cast::SimulatedCast;
use crate::{DEFAULT_MAC, DEFAULT_NAME, Rejection, TV_FEATURES, TvCertificate, Wire};

/// How often the TV pings an open session, as a real TV does. The client answers; its idle limit
/// is longer.
pub const PING_INTERVAL: Duration = Duration::from_secs(5);

/// How long closing waits for the client to take the TLS close message.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

/// How long a port waits after a failed accept before it accepts again.
const ACCEPT_RETRY: Duration = Duration::from_millis(10);

/// What the simulated TV is: its certificate, what it tells about itself and what it supports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TvConfig {
    /// Device name in the certificate.
    pub name: String,
    /// MAC address in the certificate, as `AA:BB:CC:DD:EE:FF`.
    pub mac: String,
    /// Manufacturer the remote service reports.
    pub manufacturer: String,
    /// Model the remote service reports.
    pub model: String,
    /// Software version the remote service reports.
    pub software_version: String,
    /// Features the TV supports, as the bits of the protocol.
    pub features: i32,
    /// Whether the TV is on when it starts.
    pub is_on: bool,
    /// Whether the TV also offers Google Cast, on a port of its own ([`SimulatedTv::cast`]).
    pub cast: bool,
}

impl Default for TvConfig {
    /// A TV named [`DEFAULT_NAME`] with [`DEFAULT_MAC`], made by "Acme", every feature, on,
    /// without Google Cast.
    fn default() -> Self {
        Self {
            name: DEFAULT_NAME.to_owned(),
            mac: DEFAULT_MAC.to_owned(),
            manufacturer: "Acme".to_owned(),
            model: "Fake TV".to_owned(),
            software_version: "9.9".to_owned(),
            features: TV_FEATURES,
            is_on: true,
            cast: false,
        }
    }
}

/// A key press the TV received.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPress {
    /// The key code of the protocol.
    pub key_code: i32,
    /// The direction of the protocol: short, start of a long press, end of a long press.
    pub direction: i32,
}

/// What happened at the TV since it started.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Record {
    /// Client certificates the remote service refused with the alert of a [`Rejection`].
    pub rejected: usize,
    /// Sessions the remote service started: it sent "remote start".
    pub sessions: usize,
    /// Sessions open now.
    pub open: usize,
    /// Key presses received, in order.
    pub keys: Vec<KeyPress>,
    /// App links received, in order.
    pub app_links: Vec<String>,
    /// TLS connections the pairing port accepted.
    pub pairing_connections: usize,
    /// Pairing requests the pairing port received: a client started a pairing.
    pub pairing_requests: usize,
    /// Connections of the pairing port open now.
    pub pairing_open: usize,
    /// Pairings that ended with the right secret: the client's certificate is paired.
    pub paired: usize,
}

/// What the pairing port does with a pairing request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PairingMode {
    /// Closes the connection: the TV never pairs. The default.
    #[default]
    Never,
    /// Pairs as a TV does: shows a code ([`SimulatedTv::shown_code`]), accepts the secret of
    /// that code and from then on accepts the client's certificate on the remote service.
    Pairs,
    /// Takes the request and never answers, as a TV with an old pairing dialog open.
    Silent,
}

/// The state of the pairing port.
#[derive(Debug, Default)]
struct Pairing {
    mode: PairingMode,
    /// The next secret is answered with an error status.
    refuse_next: bool,
    /// The next code is dismissed as soon as it is shown.
    dismiss_next: bool,
    /// The code shown now.
    shown: Option<String>,
    /// The random part of the next code.
    nonce: u16,
}

/// What the TV reports to its sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Reported {
    is_on: bool,
    app: Option<String>,
    volume: Option<Volume>,
}

/// What the ports and their connections share with the [`SimulatedTv`].
struct Shared {
    config: TvConfig,
    close_after: Mutex<Option<Duration>>,
    reported: watch::Sender<Reported>,
    /// Every change closes the sessions that are open.
    close: watch::Sender<u64>,
    record: watch::Sender<Record>,
    pairing: Mutex<Pairing>,
    /// Every change closes the pairing connections that are open, as a dismissed dialog.
    dismiss: watch::Sender<u64>,
    /// The client certificates paired with the TV, as DER.
    paired: Arc<Mutex<Vec<Vec<u8>>>>,
    /// The key of the TV's certificate, part of the pairing secret.
    key: RsaPublicKey,
}

/// A TV on the loopback interface that serves by itself: the remote service and the pairing port,
/// both presenting one certificate with the name and MAC of its [`TvConfig`].
///
/// The remote service accepts sessions from every client certificate, unless told to
/// [`reject`](Self::reject) them; it starts each session as a TV does, pings it every
/// [`PING_INTERVAL`], reports power, app and volume, and records the keys and app links it
/// receives. The pairing port accepts every client certificate and closes the connection when a
/// pairing request arrives: it never pairs, unless [`set_pairing`](Self::set_pairing) makes it
/// pair. With [`TvConfig::cast`] it also runs a Google Cast receiver at the same address. Dropping
/// the TV closes every connection.
pub struct SimulatedTv {
    certificate: TvCertificate,
    remote_port: u16,
    pairing_port: u16,
    cast: Option<SimulatedCast>,
    rejection: Arc<Mutex<Option<Rejection>>>,
    shared: Arc<Shared>,
    tasks: [JoinHandle<()>; 2],
}

impl std::fmt::Debug for SimulatedTv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SimulatedTv")
            .field("config", &self.shared.config)
            .field("remote_port", &self.remote_port)
            .field("pairing_port", &self.pairing_port)
            .finish_non_exhaustive()
    }
}

impl SimulatedTv {
    /// Starts the TV: a remote service and a pairing port on free ports of `127.0.0.1`.
    ///
    /// # Panics
    ///
    /// If no loopback port can be bound.
    pub async fn start(config: TvConfig) -> Self {
        let certificate = TvCertificate::generate(&config.name, &config.mac);
        let key = DeviceCertificate::parse(certificate.der())
            .expect("the TV's own certificate")
            .public_key;
        let paired = Arc::new(Mutex::new(Vec::new()));
        let (record, _) = watch::channel(Record::default());
        let shared = Arc::new(Shared {
            reported: watch::channel(Reported {
                is_on: config.is_on,
                app: None,
                volume: None,
            })
            .0,
            close_after: Mutex::new(None),
            close: watch::channel(0).0,
            record,
            pairing: Mutex::new(Pairing {
                nonce: 0x12AB,
                ..Pairing::default()
            }),
            dismiss: watch::channel(0).0,
            paired: Arc::clone(&paired),
            key,
            config,
        });

        let rejection = Arc::new(Mutex::new(None));
        let counter = Arc::clone(&shared);
        let remote = TlsAcceptor::from(Arc::new(certificate.server_config(
            Arc::clone(&rejection),
            paired,
            Box::new(move || counter.record.send_modify(|r| r.rejected += 1)),
        )));
        // The pairing port takes every client certificate, as on a TV.
        let pairing = TlsAcceptor::from(Arc::new(certificate.server_config(
            Arc::new(Mutex::new(None)),
            Arc::default(),
            Box::new(|| {}),
        )));
        let remote_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let pairing_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let remote_port = remote_listener.local_addr().expect("address").port();
        let pairing_port = pairing_listener.local_addr().expect("address").port();
        let cast = if shared.config.cast {
            Some(SimulatedCast::start(&certificate).await)
        } else {
            None
        };

        let tasks = [
            tokio::spawn(accept_loop(
                remote_listener,
                remote,
                Arc::clone(&shared),
                serve_remote,
            )),
            tokio::spawn(accept_loop(
                pairing_listener,
                pairing,
                Arc::clone(&shared),
                serve_pairing,
            )),
        ];
        Self {
            certificate,
            remote_port,
            pairing_port,
            cast,
            rejection,
            shared,
            tasks,
        }
    }

    /// The address both ports listen on.
    #[must_use]
    pub fn address(&self) -> &'static str {
        "127.0.0.1"
    }

    /// The port of the remote service.
    #[must_use]
    pub fn remote_port(&self) -> u16 {
        self.remote_port
    }

    /// The pairing port.
    #[must_use]
    pub fn pairing_port(&self) -> u16 {
        self.pairing_port
    }

    /// The Google Cast receiver of a TV with [`TvConfig::cast`], at the same address.
    #[must_use]
    pub fn cast(&self) -> Option<&SimulatedCast> {
        self.cast.as_ref()
    }

    /// The port of Google Cast, for a TV with [`TvConfig::cast`].
    #[must_use]
    pub fn cast_port(&self) -> Option<u16> {
        self.cast.as_ref().map(SimulatedCast::port)
    }

    /// The certificate both ports present.
    #[must_use]
    pub fn certificate(&self) -> &CertificateDer<'static> {
        self.certificate.der()
    }

    /// What the TV is.
    #[must_use]
    pub fn config(&self) -> &TvConfig {
        &self.shared.config
    }

    /// The identifier a client derives from the certificate: the MAC without separators.
    #[must_use]
    pub fn device_id(&self) -> String {
        self.shared.config.mac.replace(':', "")
    }

    /// From the next handshake on, the remote service refuses every client certificate with the
    /// alert of `rejection`, as a TV whose pairings were removed; `None` accepts them again. Open
    /// sessions stay open.
    pub fn reject(&self, rejection: Option<Rejection>) {
        *self
            .rejection
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = rejection;
    }

    /// Every session started from now on is closed by the TV `after` it started; `None` keeps
    /// them open.
    pub fn close_after(&self, after: Option<Duration>) {
        *self
            .shared
            .close_after
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = after;
    }

    /// Closes the sessions open now, and the connections still starting, with a TLS close.
    pub fn close_sessions(&self) {
        self.shared.close.send_modify(|n| *n += 1);
    }

    /// Switches the TV on or off and reports it to the open sessions.
    pub fn set_power(&self, is_on: bool) {
        self.shared.reported.send_modify(|r| r.is_on = is_on);
    }

    /// Brings the app `package` to the foreground and reports it to the open sessions.
    pub fn set_app(&self, package: &str) {
        self.shared
            .reported
            .send_modify(|r| r.app = Some(package.to_owned()));
    }

    /// Sets the volume and reports it to the open sessions.
    pub fn set_volume(&self, volume: Volume) {
        self.shared
            .reported
            .send_modify(|r| r.volume = Some(volume));
    }

    /// What the pairing port does with the next pairing request.
    pub fn set_pairing(&self, mode: PairingMode) {
        self.pairing().mode = mode;
    }

    /// The pairing port takes pairing requests and never answers them.
    pub fn silent_pairing(&self) {
        self.set_pairing(PairingMode::Silent);
    }

    /// The code the TV shows now, while a pairing waits for it.
    #[must_use]
    pub fn shown_code(&self) -> Option<String> {
        self.pairing().shown.clone()
    }

    /// The code the TV will show at the next pairing of the client with this key, for a test
    /// that has to know it before the pairing starts.
    #[must_use]
    pub fn next_code(&self, client: &RsaPublicKey) -> String {
        let nonce = self.pairing().nonce.to_be_bytes();
        code_and_secret(client, &self.shared.key, nonce).0
    }

    /// The next secret a client sends is answered with an error status, as a TV that refuses
    /// the code, and the connection is closed.
    pub fn refuse_next_code(&self) {
        self.pairing().refuse_next = true;
    }

    /// The next code shown is dismissed at once: the TV closes the connection right after it
    /// showed the code, as a user who dismisses the pairing dialog before the code is entered.
    pub fn dismiss_next_code(&self) {
        self.pairing().dismiss_next = true;
    }

    /// Closes the open pairing connections, as a user who dismisses the pairing dialog.
    pub fn dismiss(&self) {
        self.shared.dismiss.send_modify(|n| *n += 1);
    }

    /// Forgets every paired client certificate, as a user who removes the paired remotes.
    pub fn forget_pairings(&self) {
        self.shared
            .paired
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    fn pairing(&self) -> std::sync::MutexGuard<'_, Pairing> {
        self.shared
            .pairing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// What happened so far.
    #[must_use]
    pub fn record(&self) -> Record {
        self.shared.record.borrow().clone()
    }

    /// Waits until what happened satisfies `condition`, and returns it. Wrap it in a timeout.
    ///
    /// # Panics
    ///
    /// Never: the TV holds the record while it lives.
    pub async fn wait_for(&self, condition: impl FnMut(&Record) -> bool) -> Record {
        let mut record = self.shared.record.subscribe();
        let seen = record.wait_for(condition).await.expect("the TV is alive");
        seen.clone()
    }
}

impl Drop for SimulatedTv {
    /// Closes both ports and every connection.
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// Accepts connections on one port and serves each in its own task, the handshake included, so
/// that a slow client does not hold the port. The tasks end with the loop.
async fn accept_loop<F, Fut>(
    listener: TcpListener,
    acceptor: TlsAcceptor,
    shared: Arc<Shared>,
    serve: F,
) where
    F: Fn(Arc<Shared>, TlsStream<TcpStream>, watch::Receiver<u64>) -> Fut + Copy + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let mut connections = JoinSet::new();
    loop {
        let tcp = match listener.accept().await {
            Ok((tcp, _)) => tcp,
            Err(_) => {
                // Out of descriptors or a connection aborted before it was taken: try again
                // shortly instead of spinning.
                tokio::time::sleep(ACCEPT_RETRY).await;
                continue;
            }
        };
        while connections.try_join_next().is_some() {}
        // Subscribed at once: a session that is still starting is closed as well.
        let close = shared.close.subscribe();
        let acceptor = acceptor.clone();
        let shared = Arc::clone(&shared);
        connections.spawn(async move {
            // A refused client certificate ends here; the verifier counted it.
            if let Ok(stream) = acceptor.accept(tcp).await {
                serve(shared, stream, close).await;
            }
        });
    }
}

/// Counts an open session in the record while it lives.
struct Open(Arc<Shared>);

impl Open {
    fn new(shared: &Arc<Shared>) -> Self {
        shared.record.send_modify(|r| {
            r.sessions += 1;
            r.open += 1;
        });
        Self(Arc::clone(shared))
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.0.record.send_modify(|r| r.open -= 1);
    }
}

/// Serves one session of the remote service until the client closes it, the TV is told to close
/// it, or a write fails.
async fn serve_remote(
    shared: Arc<Shared>,
    stream: TlsStream<TcpStream>,
    mut close: watch::Receiver<u64>,
) {
    let mut wire = Wire::<RemoteMessage>::new(stream);
    let mut reported = shared.reported.subscribe();
    let started = tokio::select! {
        started = start_session(&mut wire, &shared, &mut reported) => started,
        _ = close.changed() => None,
    };
    let Some((mut last, _open)) = started else {
        return close_wire(wire).await;
    };
    let close_after = *shared
        .close_after
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let close_at = close_after.map(|after| Instant::now() + after);
    let mut ping = tokio::time::interval_at(Instant::now() + PING_INTERVAL, PING_INTERVAL);
    let mut ping_value = 0;

    loop {
        tokio::select! {
            message = wire.next() => match message {
                None | Some(Err(_)) => break,
                Some(Ok(message)) => record(&shared, message),
            },
            changed = reported.changed() => {
                if changed.is_err() {
                    break;
                }
                let now = reported.borrow_and_update().clone();
                let sent = send_changes(&mut wire, &last, &now).await;
                last = now;
                if sent.is_err() {
                    break;
                }
            },
            _ = close.changed() => break,
            () = sleep_until(close_at) => break,
            _ = ping.tick() => {
                ping_value += 1;
                let ping = RemoteMessage {
                    remote_ping_request: Some(RemotePingRequest { val1: ping_value, val2: 0 }),
                    ..Default::default()
                };
                if wire.send(ping).await.is_err() {
                    break;
                }
            },
        }
    }
    close_wire(wire).await;
}

/// Starts a session as a TV does: "configure" with the device information, "set active" with the
/// features, each answered by the client, then "remote start" with the power state, the app and
/// the volume. The session counts as started, and open, before "remote start" is sent, so the
/// record shows it once the client is ready. Returns what was reported and the session's count,
/// `None` if the client went away.
async fn start_session(
    wire: &mut Wire<RemoteMessage>,
    shared: &Arc<Shared>,
    reported: &mut watch::Receiver<Reported>,
) -> Option<(Reported, Open)> {
    let config = &shared.config;
    let configure = RemoteMessage {
        remote_configure: Some(RemoteConfigure {
            code1: config.features,
            device_info: Some(RemoteDeviceInfo {
                model: config.model.clone(),
                vendor: config.manufacturer.clone(),
                app_version: config.software_version.clone(),
                ..Default::default()
            }),
        }),
        ..Default::default()
    };
    wire.send(configure).await.ok()?;
    wait_for_message(wire, |m| m.remote_configure.is_some()).await?;
    let set_active = RemoteMessage {
        remote_set_active: Some(RemoteSetActive {
            active: config.features,
        }),
        ..Default::default()
    };
    wire.send(set_active).await.ok()?;
    wait_for_message(wire, |m| m.remote_set_active.is_some()).await?;

    let now = reported.borrow_and_update().clone();
    let start = RemoteMessage {
        remote_start: Some(RemoteStart { started: now.is_on }),
        ..Default::default()
    };
    let open = Open::new(shared);
    wire.send(start).await.ok()?;
    let nothing = Reported {
        is_on: now.is_on,
        app: None,
        volume: None,
    };
    send_changes(wire, &nothing, &now).await.ok()?;
    Some((now, open))
}

/// Reads until a message for which `wanted` holds; `None` if the client closed the connection or
/// sent something that is not a message.
async fn wait_for_message(
    wire: &mut Wire<RemoteMessage>,
    wanted: impl Fn(&RemoteMessage) -> bool,
) -> Option<RemoteMessage> {
    loop {
        let message = wire.next().await?.ok()?;
        if wanted(&message) {
            return Some(message);
        }
    }
}

/// Sends what changed between `last` and `now`.
async fn send_changes(
    wire: &mut Wire<RemoteMessage>,
    last: &Reported,
    now: &Reported,
) -> Result<(), std::io::Error> {
    if now.is_on != last.is_on {
        wire.send(RemoteMessage {
            remote_start: Some(RemoteStart { started: now.is_on }),
            ..Default::default()
        })
        .await?;
    }
    if let Some(app) = now
        .app
        .as_ref()
        .filter(|app| now.app != last.app && !app.is_empty())
    {
        wire.send(RemoteMessage {
            remote_ime_key_inject: Some(RemoteImeKeyInject {
                app_info: Some(RemoteAppInfo {
                    app_package: app.clone(),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        })
        .await?;
    }
    if let Some(volume) = now.volume.filter(|_| now.volume != last.volume) {
        wire.send(RemoteMessage {
            remote_set_volume_level: Some(RemoteSetVolumeLevel {
                volume_max: volume.max,
                volume_level: volume.level,
                volume_muted: volume.muted,
                ..Default::default()
            }),
            ..Default::default()
        })
        .await?;
    }
    Ok(())
}

/// Records a key press or an app link; everything else is taken without an answer.
fn record(shared: &Shared, message: RemoteMessage) {
    if let Some(key) = message.remote_key_inject {
        shared.record.send_modify(|r| {
            r.keys.push(KeyPress {
                key_code: key.key_code,
                direction: key.direction,
            });
        });
    }
    if let Some(link) = message.remote_app_link_launch_request {
        shared
            .record
            .send_modify(|r| r.app_links.push(link.app_link));
    }
}

/// Counts an open pairing connection in the record while it lives, and takes the code off the
/// screen when it ends.
struct PairingOpen(Arc<Shared>);

impl PairingOpen {
    fn new(shared: &Arc<Shared>) -> Self {
        shared.record.send_modify(|r| {
            r.pairing_connections += 1;
            r.pairing_open += 1;
        });
        Self(Arc::clone(shared))
    }
}

impl Drop for PairingOpen {
    fn drop(&mut self) {
        self.0
            .pairing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .shown = None;
        self.0.record.send_modify(|r| r.pairing_open -= 1);
    }
}

/// A message of the pairing protocol with version 2 and the status.
fn polo(status: Status, message: OuterMessage) -> OuterMessage {
    OuterMessage {
        protocol_version: 2,
        status: status as i32,
        ..message
    }
}

/// Serves one connection of the pairing port: counts it, and answers a pairing request as the
/// [`PairingMode`] says: closes the connection, pairs, or stays silent. A dismissal closes it.
async fn serve_pairing(
    shared: Arc<Shared>,
    stream: TlsStream<TcpStream>,
    mut close: watch::Receiver<u64>,
) {
    let _open = PairingOpen::new(&shared);
    let mut dismiss = shared.dismiss.subscribe();
    // The client's certificate: its key is part of the secret, and it is paired at the end.
    let client = stream
        .get_ref()
        .1
        .peer_certificates()
        .and_then(<[_]>::first)
        .map(|der| der.as_ref().to_vec());
    let mut wire = Wire::<OuterMessage>::new(stream);
    let mut secret = None;
    loop {
        let message = tokio::select! {
            message = wire.next() => match message {
                Some(Ok(message)) => message,
                None | Some(Err(_)) => break,
            },
            _ = close.changed() => break,
            _ = dismiss.changed() => break,
        };
        let mode = shared
            .pairing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .mode;
        let answer = if message.pairing_request.is_some() {
            shared.record.send_modify(|r| r.pairing_requests += 1);
            match mode {
                PairingMode::Never => break,
                PairingMode::Silent => continue,
                PairingMode::Pairs => OuterMessage {
                    pairing_request_ack: Some(PairingRequestAck::default()),
                    ..Default::default()
                },
            }
        } else if mode != PairingMode::Pairs {
            continue;
        } else if message.options.is_some() {
            OuterMessage {
                options: Some(PoloOptions::default()),
                ..Default::default()
            }
        } else if message.configuration.is_some() {
            // The code is on the screen before the client learns that it is.
            secret = client
                .as_deref()
                .and_then(|client| show_code(&shared, client));
            OuterMessage {
                configuration_ack: Some(ConfigurationAck::default()),
                ..Default::default()
            }
        } else if let Some(sent) = message.secret {
            let refuse = std::mem::take(
                &mut shared
                    .pairing
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .refuse_next,
            );
            if refuse || secret.as_deref() != Some(sent.secret.as_slice()) {
                let status = if refuse {
                    Status::Error
                } else {
                    Status::BadSecret
                };
                let _ = wire.send(polo(status, OuterMessage::default())).await;
                break;
            }
            if let Some(client) = client.clone() {
                shared
                    .paired
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(client);
            }
            shared.record.send_modify(|r| r.paired += 1);
            OuterMessage {
                secret_ack: Some(SecretAck { secret: Vec::new() }),
                ..Default::default()
            }
        } else {
            continue;
        };
        let shows_code = answer.configuration_ack.is_some();
        if wire.send(polo(Status::Ok, answer)).await.is_err() {
            break;
        }
        let dismissed = shows_code
            && std::mem::take(
                &mut shared
                    .pairing
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .dismiss_next,
            );
        if dismissed {
            break;
        }
    }
    close_wire(wire).await;
}

/// Shows a new code for the client with the certificate `client` (DER) and returns the secret
/// that belongs to it; `None` if the certificate has no RSA key.
fn show_code(shared: &Shared, client: &[u8]) -> Option<Vec<u8>> {
    let client = DeviceCertificate::parse(&CertificateDer::from(client.to_vec()))
        .ok()?
        .public_key;
    let mut pairing = shared
        .pairing
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let nonce = pairing.nonce.to_be_bytes();
    pairing.nonce = pairing.nonce.wrapping_add(0x0101);
    let (code, secret) = code_and_secret(&client, &shared.key, nonce);
    pairing.shown = Some(code);
    Some(secret)
}

/// The code a TV shows for the two keys and the random part `nonce`, and the secret of it.
fn code_and_secret(client: &RsaPublicKey, tv: &RsaPublicKey, nonce: [u8; 2]) -> (String, Vec<u8>) {
    let secret = Sha256::new()
        .chain_update(&client.modulus)
        .chain_update(&client.exponent)
        .chain_update(&tv.modulus)
        .chain_update(&tv.exponent)
        .chain_update(nonce)
        .finalize();
    let code = format!("{:02X}{:02X}{:02X}", secret[0], nonce[0], nonce[1]);
    (code, secret.to_vec())
}

/// Closes a connection with a TLS close, or drops it if the client does not take it in time.
async fn close_wire<M: prost::Message + Default>(wire: Wire<M>) {
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, wire.close()).await;
}

/// Sleeps until the deadline, or forever without one.
async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}
