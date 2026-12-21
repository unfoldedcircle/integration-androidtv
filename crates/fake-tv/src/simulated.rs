//! A TV that serves by itself: the remote service and the pairing port.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use androidtv_remote::DeviceCertificate;
use androidtv_remote::device_cert::RsaPublicKey;
use androidtv_remote::proto::polo::outer_message::{Payload, Status};
use androidtv_remote::proto::polo::{
    ConfigurationAck, Options as PoloOptions, OuterMessage, PairingRequestAck, SecretAck,
};
use androidtv_remote::proto::remote::client_message::MessageType as FromClient;
use androidtv_remote::proto::remote::remote_adjust_volume_level::Adjustment;
use androidtv_remote::proto::remote::remote_volume_state::VolumeControl as RemoteVolumeControl;
use androidtv_remote::proto::remote::server_message::MessageType as ToClient;
use androidtv_remote::proto::remote::{
    ClientMessage, RemoteConfigureDone, RemoteDeviceInfo, RemoteEditorInfo, RemoteEmpty,
    RemoteError, RemoteErrorCode, RemoteImeShowRequest, RemoteImeStartInput, RemoteImeTextChanged,
    RemoteKeyCode, RemotePingRequest, RemoteServerConfigure, RemoteStart, RemoteVoiceBegin,
    RemoteVoiceEnd, RemoteVoiceSessionRequest, RemoteVolumeState, ServerMessage,
};
use androidtv_remote::session::{TextField, Volume, VolumeControl};
use rustls::pki_types::CertificateDer;
use sha2::{Digest, Sha256};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::Instant;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

use crate::cast::SimulatedCast;
use crate::text::{BatchEdit, Field};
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
    /// Android version the remote service reports, left out when empty.
    pub os_version: String,
    /// Features the TV supports, as the bits of the protocol.
    pub features: i32,
    /// Whether the TV is on when it starts.
    pub is_on: bool,
    /// Whether the TV also offers Google Cast, on a port of its own ([`SimulatedTv::cast`]).
    pub cast: bool,
    /// Voice codecs the TV lists besides PCM, as numbers of `RemoteVoiceCodec` (1 is LC3).
    pub voice_codecs: Vec<i32>,
    /// Key codes after which the TV asks for a voice session, while the client has voice
    /// active.
    pub voice_keys: Vec<i32>,
    /// Whether a push-to-talk session starts. If not, the TV answers error 8 and keeps the
    /// connection, as when its assistant cannot be started.
    pub push_to_talk_starts: bool,
}

/// The package a [`SimulatedTv`] names as the app that records after a voice key.
pub const ASSISTANT_PACKAGE: &str = "com.google.android.katniss";

/// The package a [`SimulatedTv`] names for a voice session nobody asked for
/// ([`SimulatedTv::request_voice`]).
pub const RECORDER_PACKAGE: &str = "com.example.recorder";

impl Default for TvConfig {
    /// A TV named [`DEFAULT_NAME`] with [`DEFAULT_MAC`], made by "Acme", every feature, on,
    /// without Google Cast, without voice codecs besides PCM, asking for a voice session after
    /// the search, assist and voice-assist keys, and starting push-to-talk.
    fn default() -> Self {
        Self {
            name: DEFAULT_NAME.to_owned(),
            mac: DEFAULT_MAC.to_owned(),
            manufacturer: "Acme".to_owned(),
            model: "Fake TV".to_owned(),
            software_version: "9.9".to_owned(),
            os_version: String::new(),
            features: TV_FEATURES,
            is_on: true,
            cast: false,
            voice_codecs: Vec::new(),
            // KEYCODE_SEARCH, KEYCODE_ASSIST, KEYCODE_VOICE_ASSIST.
            voice_keys: vec![84, 219, 231],
            push_to_talk_starts: true,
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

/// A "voice begin" of the client the TV accepted, as it was sent: 0 means not set (8000 Hz,
/// mono, 16-bit by default).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceBegin {
    /// The session: positive for one the TV asked for, negative for push-to-talk.
    pub session_id: i32,
    /// The sample rate.
    pub sample_rate: i32,
    /// The channel configuration (16 is mono).
    pub channel_config: i32,
    /// The audio format (2 is 16-bit PCM).
    pub audio_format: i32,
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
    /// The app link launch requests received, with all their fields, in order.
    pub app_launches: Vec<AppLaunchRequest>,
    /// TLS connections the pairing port accepted.
    pub pairing_connections: usize,
    /// Pairing requests the pairing port received: a client started a pairing.
    pub pairing_requests: usize,
    /// Connections of the pairing port open now.
    pub pairing_open: usize,
    /// Pairings that ended with the right secret: the client's certificate is paired.
    pub paired: usize,
    /// Voice sessions the TV asked for, in order.
    pub voice_requests: Vec<i32>,
    /// The client's "voice begin" messages the TV accepted, in order.
    pub voice_begins: Vec<VoiceBegin>,
    /// The audio of the accepted voice sessions, as received: the bytes of field 31.
    pub voice_audio: Vec<u8>,
    /// The size of each "voice payload" message of an accepted session.
    pub voice_chunks: Vec<usize>,
    /// Sessions the client ended or declined with "voice end", in order.
    pub voice_ends: Vec<i32>,
    /// Sessions the TV ended itself with field 31, in order.
    pub voice_ended_by_tv: Vec<i32>,
    /// Error codes the TV sent, in order.
    pub errors: Vec<i32>,
    /// The client's volume requests, in order: also those the TV ignored.
    pub volume_requests: Vec<VolumeRequest>,
    /// The client's "batch edit" messages, in order: also those the TV ignored.
    pub batch_edits: Vec<BatchEdit>,
    /// The editor actions of the applied batch edits, in order.
    pub editor_actions: Vec<i32>,
    /// The key codes of the client's "input-method key" messages, in order.
    pub ime_keys: Vec<i32>,
    /// The client's requests to show (`true`) or hide the keyboard, in order.
    pub keyboard_requests: Vec<bool>,
    /// What the clients typed blind (batch edits for the editor 0, input-method `DEL`) while no
    /// field had the focus.
    pub typed_blind: String,
}

/// An "app link launch request" of the client, as it was sent: `None` is a field left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppLaunchRequest {
    /// The link (`app_link`).
    pub app_link: Option<String>,
    /// The app to open the link in (`package_name`).
    pub package_name: Option<String>,
    /// Whether to open the Play Store page of a package that is not installed.
    pub redirect_to_play_store: Option<bool>,
    /// Whether the app is to start playback (`android.intent.extra.START_PLAYBACK`).
    pub start_playback: Option<bool>,
}

/// A volume request of the client, as it was sent: `None` is a field left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeRequest {
    /// "Set volume level".
    Set {
        /// The output device it names.
        device_id: Option<i32>,
        /// The level to set.
        level: Option<i32>,
        /// The mute state to set.
        muted: Option<bool>,
    },
    /// "Adjust volume level".
    Adjust {
        /// The output device it names.
        device_id: Option<i32>,
        /// The number of the step (`RAISE` 0, `LOWER` 1, `TOGGLE_MUTE` 2), 0 when left out.
        adjustment: i32,
    },
}

impl VolumeRequest {
    /// The output device the request names; 0 when left out, as the TV reads it.
    fn device_id(self) -> i32 {
        match self {
            Self::Set { device_id, .. } | Self::Adjust { device_id, .. } => {
                device_id.unwrap_or_default()
            }
        }
    }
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
    /// The text field that has the focus.
    field: Option<Field>,
    /// Counts the changes of the focus: each is sent as "start input".
    focus_changes: u64,
    /// Whether the keyboard is shown.
    keyboard: bool,
}

impl Reported {
    /// Nothing reported yet, with the power state `is_on`.
    fn nothing(is_on: bool) -> Self {
        Self {
            is_on,
            app: None,
            volume: None,
            field: None,
            focus_changes: 0,
            keyboard: false,
        }
    }
}

/// What the ports and their connections share with the [`SimulatedTv`].
struct Shared {
    config: TvConfig,
    close_after: Mutex<Option<Duration>>,
    /// The TV ends a voice session this long after it began.
    end_voice_after: Mutex<Option<Duration>>,
    /// Every change ends the open voice sessions from the TV's side.
    end_voice: watch::Sender<u64>,
    /// Every change makes the TV ask each session for a voice session nobody started.
    request_voice: watch::Sender<u64>,
    /// Every change is a key from elsewhere: sessions that typed blind are told.
    external_key: watch::Sender<u64>,
    reported: watch::Sender<Reported>,
    /// The number of the next session, for "text changed" marked as a session's own edit.
    next_session: AtomicU64,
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
            reported: watch::channel(Reported::nothing(config.is_on)).0,
            next_session: AtomicU64::new(1),
            close_after: Mutex::new(None),
            end_voice_after: Mutex::new(None),
            end_voice: watch::channel(0).0,
            request_voice: watch::channel(0).0,
            external_key: watch::channel(0).0,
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

    /// The TV ends every voice session `after` it began, with field 31, as a TV that stopped
    /// listening; `None` leaves them to the client.
    pub fn end_voice_after(&self, after: Option<Duration>) {
        *self
            .shared
            .end_voice_after
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = after;
    }

    /// The TV ends the voice sessions open now, with field 31.
    pub fn end_voice(&self) {
        self.shared.end_voice.send_modify(|n| *n += 1);
    }

    /// The TV asks every open session for a voice session nobody started, as when an app on the
    /// TV begins recording.
    pub fn request_voice(&self) {
        self.shared.request_voice.send_modify(|n| *n += 1);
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

    /// Sets the volume and its output device and reports them to the open sessions. Volume
    /// requests of a client that has the volume feature active and names this output device
    /// change it, and the change is reported, as a TV does; others are recorded and ignored.
    pub fn set_volume(&self, volume: Volume) {
        self.shared
            .reported
            .send_modify(|r| r.volume = Some(volume));
    }

    /// Gives `field` the focus and shows the keyboard, and reports both to the open sessions:
    /// "start input" with the field and its text (empty with id 1 when `field.text` is `None`),
    /// then the keyboard. The field's package is the app in the foreground when it has none.
    ///
    /// With the input-method feature active, a session's "batch edit" with edits for this
    /// field's editor with the latest text id (or any id after its own edit) is applied: the text
    /// changes, gets a new id and is reported as "text changed", marked as predicted to that
    /// session only; an edit for another editor, with a stale id or without edits is recorded and
    /// dropped. A batch for the editor 0 is typed blind as key events: per "replace text" `end -
    /// start` deletions, then the text, into the focused field (reported as not predicted) or,
    /// without one, into [`Record::typed_blind`]; such a session gets the "external key event"
    /// after [`SimulatedTv::key_from_elsewhere`]. An "input-method key" types a letter (lower
    /// case), a digit or the space at the end and `DEL` deletes, reported as not predicted. A
    /// request to show or hide the keyboard is applied and reported.
    pub fn focus_field(&self, field: TextField) {
        self.shared.reported.send_modify(|r| {
            let mut field = Field::new(field);
            if field.info.package.is_empty() {
                field.info.package = r.app.clone().unwrap_or_default();
            }
            r.field = Some(field);
            r.focus_changes += 1;
            r.keyboard = true;
        });
    }

    /// No field has the focus any more, and the keyboard is hidden: reported as "start input"
    /// with the app only, then the keyboard.
    pub fn clear_focus(&self) {
        self.shared.reported.send_modify(|r| {
            r.field = None;
            r.focus_changes += 1;
            r.keyboard = false;
        });
    }

    /// Sets the text of the focused field as if typed on the TV, and reports it as "text
    /// changed", not predicted. Without a focused field nothing happens.
    pub fn set_field_text(&self, text: &str) {
        self.shared
            .reported
            .send_if_modified(|r| match &mut r.field {
                Some(field) => {
                    field.set_text(text);
                    true
                }
                None => false,
            });
    }

    /// A key arrives from elsewhere, for example the TV's own remote: every session that typed
    /// blind gets the "external key event".
    pub fn key_from_elsewhere(&self) {
        self.shared.external_key.send_modify(|n| *n += 1);
    }

    /// The text of the focused field; `None` without one.
    #[must_use]
    pub fn field_text(&self) -> Option<String> {
        self.shared
            .reported
            .borrow()
            .field
            .as_ref()
            .map(|field| field.text.clone())
    }

    /// Whether the keyboard is shown.
    #[must_use]
    pub fn keyboard_shown(&self) -> bool {
        self.shared.reported.borrow().keyboard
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
    let mut wire = RemoteWire::new(stream);
    let mut reported = shared.reported.subscribe();
    let mut end_voice = shared.end_voice.subscribe();
    let mut request_voice = shared.request_voice.subscribe();
    let mut external_key = shared.external_key.subscribe();
    let started = tokio::select! {
        started = start_session(&mut wire, &shared, &mut reported) => started,
        _ = close.changed() => None,
    };
    let Some((mut last, _open, active, session)) = started else {
        return close_wire(wire).await;
    };
    let mut voice = VoiceTv::new(active, &shared.config, shared.record.clone());
    let close_after = *shared
        .close_after
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let close_at = close_after.map(|after| Instant::now() + after);
    let mut ping = tokio::time::interval_at(Instant::now() + PING_INTERVAL, PING_INTERVAL);
    let mut ping_value = 0;
    // Whether the client typed for no known field.
    let mut typed_blind = false;

    loop {
        let end_voice_after = *shared
            .end_voice_after
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let end_voice_at = voice.end_at(end_voice_after);
        let reactions = tokio::select! {
            message = wire.next() => match message {
                None | Some(Err(_)) => break,
                Some(Ok(message)) => {
                    record(&shared, &message);
                    change_volume(&shared, active, &message);
                    typed_blind |= edit_text(&shared, session, active, &message);
                    voice.on_message(message)
                }
            },
            _ = end_voice.changed() => voice.end(),
            () = sleep_until(end_voice_at) => voice.end(),
            _ = request_voice.changed() => voice.request(RECORDER_PACKAGE),
            _ = external_key.changed() => {
                let event = to_client(ToClient::RemoteImeExternalKeyEvent(RemoteEmpty {}));
                if typed_blind { vec![Reaction::Send(Box::new(event))] } else { Vec::new() }
            },
            changed = reported.changed() => {
                if changed.is_err() {
                    break;
                }
                let now = reported.borrow_and_update().clone();
                let sent = send_changes(&mut wire, &last, &now, session).await;
                last = now;
                if sent.is_err() {
                    break;
                }
                Vec::new()
            },
            _ = close.changed() => break,
            () = sleep_until(close_at) => break,
            _ = ping.tick() => {
                ping_value += 1;
                let ping = to_client(ToClient::RemotePingRequest(RemotePingRequest {
                    id: Some(ping_value),
                    uptime_millis: None,
                }));
                vec![Reaction::Send(Box::new(ping))]
            },
        };
        for reaction in reactions {
            let sent = match reaction {
                Reaction::Send(message) => wire.send(*message).await,
                Reaction::Close => break,
            };
            if sent.is_err() {
                break;
            }
        }
        if voice.closing {
            break;
        }
    }
    close_wire(wire).await;
}

/// What the TV does in answer to a message.
enum Reaction {
    /// Sends a message.
    Send(Box<ServerMessage>),
    /// Closes the connection, after the messages before.
    Close,
}

/// The voice side of one session, as remote service 7.1 handles it after the maintainers'
/// analysis (2026-12-17).
struct VoiceTv {
    /// The features the client activated.
    active: i32,
    /// The keys after which the TV asks for a session.
    voice_keys: Vec<i32>,
    /// Whether push-to-talk starts.
    push_to_talk_starts: bool,
    record: watch::Sender<Record>,
    /// The last session identifier the TV gave out; they count up from 1.
    last_id: i32,
    /// The session the TV asked for and the client has not begun.
    requested: Option<i32>,
    /// The session the client began, and when.
    current: Option<(i32, Instant)>,
    /// The TV closes the connection after the reactions.
    closing: bool,
}

/// Voice sessions.
const VOICE: i32 = 1 << 3;
/// Volume reports and requests.
const VOLUME: i32 = 1 << 6;
/// Push-to-talk.
const PTT_ASSISTANT: i32 = 1 << 4;
/// Android's `AudioFormat.CHANNEL_IN_MONO`.
const CHANNEL_IN_MONO: i32 = 16;
/// Android's `AudioFormat.ENCODING_PCM_16BIT`.
const ENCODING_PCM_16BIT: i32 = 2;

impl VoiceTv {
    fn new(active: i32, config: &TvConfig, record: watch::Sender<Record>) -> Self {
        Self {
            active,
            voice_keys: config.voice_keys.clone(),
            push_to_talk_starts: config.push_to_talk_starts,
            record,
            last_id: 0,
            requested: None,
            current: None,
            closing: false,
        }
    }

    /// When the TV ends the current session by itself, `after` it began.
    fn end_at(&self, after: Option<Duration>) -> Option<Instant> {
        self.current
            .and_then(|(_, began)| after.map(|after| began + after))
    }

    fn on_message(&mut self, message: ClientMessage) -> Vec<Reaction> {
        match &message.message_type {
            Some(FromClient::RemoteKeyInject(key)) => {
                if self.active & VOICE != 0 && self.voice_keys.contains(&key.key_code()) {
                    return self.request(ASSISTANT_PACKAGE);
                }
            }
            Some(FromClient::RemoteVoiceBegin(begin)) => {
                let begin = *begin;
                return self.on_begin(begin, message);
            }
            Some(FromClient::RemoteVoicePayload(audio)) => {
                // Audio without an accepted configuration is dropped.
                if self.current.is_some() {
                    self.record.send_modify(|r| {
                        r.voice_chunks.push(audio.len());
                        r.voice_audio.extend_from_slice(audio);
                    });
                }
            }
            Some(FromClient::RemoteVoiceEnd(end)) => {
                let id = end.session_id();
                if id == 0 {
                    return self.error(RemoteErrorCode::InvalidArgument, message);
                }
                self.record.send_modify(|r| r.voice_ends.push(id));
                if self.current.is_some_and(|(current, _)| current == id) {
                    self.current = None;
                }
                if self.requested == Some(id) {
                    self.requested = None;
                }
            }
            _ => {}
        }
        Vec::new()
    }

    fn on_begin(&mut self, begin: RemoteVoiceBegin, message: ClientMessage) -> Vec<Reaction> {
        let id = begin.session_id();
        // Unset values are the defaults: 8000 Hz, mono, 16-bit.
        let valid = self.active & VOICE != 0
            && id != 0
            && begin.channel_config() == CHANNEL_IN_MONO
            && begin.audio_format() == ENCODING_PCM_16BIT
            && (id > 0 || self.active & PTT_ASSISTANT != 0);
        if !valid {
            return self.error(RemoteErrorCode::InvalidArgument, message);
        }
        if id < 0 {
            let rate = begin.sample_rate();
            if !self.push_to_talk_starts || rate <= 0 || 16_000 % rate != 0 {
                return self.error(RemoteErrorCode::VoiceSessionRejected, message);
            }
        } else if self.requested == Some(id) {
            self.requested = None;
        } else {
            // Not the session the TV asked for: it answers with field 31 for that id.
            return vec![Reaction::Send(Box::new(voice_end_from_tv(id)))];
        }
        self.current = Some((id, Instant::now()));
        self.record.send_modify(|r| {
            r.voice_begins.push(VoiceBegin {
                session_id: id,
                sample_rate: begin.sample_rate.unwrap_or_default(),
                channel_config: begin.channel_config.unwrap_or_default(),
                audio_format: begin.audio_format.unwrap_or_default(),
            });
        });
        Vec::new()
    }

    /// Asks the client for a new voice session, for the recording app `package`.
    fn request(&mut self, package: &str) -> Vec<Reaction> {
        self.last_id += 1;
        let id = self.last_id;
        self.requested = Some(id);
        self.record.send_modify(|r| r.voice_requests.push(id));
        vec![Reaction::Send(Box::new(to_client(
            ToClient::RemoteVoiceBegin(RemoteVoiceSessionRequest {
                session_id: Some(id),
                package_name: vec![package.to_owned()],
            }),
        )))]
    }

    /// Ends the current session from the TV's side.
    fn end(&mut self) -> Vec<Reaction> {
        let Some((id, _)) = self.current.take() else {
            return Vec::new();
        };
        self.record.send_modify(|r| r.voice_ended_by_tv.push(id));
        vec![Reaction::Send(Box::new(voice_end_from_tv(id)))]
    }

    /// Reports `code` about `message`; every code but 8 closes the connection.
    fn error(&mut self, code: RemoteErrorCode, message: ClientMessage) -> Vec<Reaction> {
        self.record.send_modify(|r| r.errors.push(code as i32));
        let error = to_client(ToClient::RemoteError(RemoteError {
            code: Some(code.into()),
            message: Some(message),
        }));
        if code == RemoteErrorCode::VoiceSessionRejected {
            vec![Reaction::Send(Box::new(error))]
        } else {
            self.closing = true;
            vec![Reaction::Send(Box::new(error)), Reaction::Close]
        }
    }
}

/// The TV's field 31: it stopped listening to session `id`.
fn voice_end_from_tv(id: i32) -> ServerMessage {
    to_client(ToClient::RemoteVoiceEnd(RemoteVoiceEnd {
        session_id: Some(id),
    }))
}

/// The TV's side of the remote service: the client's messages in, the TV's out.
type RemoteWire = Wire<ClientMessage, ServerMessage>;

/// A message of the TV.
fn to_client(msg: ToClient) -> ServerMessage {
    ServerMessage {
        message_type: Some(msg),
    }
}

/// Whether the client's message is a `variant`.
fn is_client(message: &ClientMessage, variant: fn(&FromClient) -> bool) -> bool {
    message.message_type.as_ref().is_some_and(variant)
}

/// Starts a session as a TV does: "configure" with the device information, "set active" with the
/// features, each answered by the client, then "remote start" with the power state, the app and
/// the volume, the text field and the keyboard. The session counts as started, and open, before
/// "remote start" is sent, so the record shows it once the client is ready. Returns what was
/// reported, the session's count, the features the client activated and the session's number,
/// `None` if the client went away.
async fn start_session(
    wire: &mut RemoteWire,
    shared: &Arc<Shared>,
    reported: &mut watch::Receiver<Reported>,
) -> Option<(Reported, Open, i32, u64)> {
    let config = &shared.config;
    let configure = to_client(ToClient::RemoteConfigure(RemoteServerConfigure {
        features: Some(config.features),
        device_info: Some(RemoteDeviceInfo {
            model: Some(config.model.clone()),
            vendor: Some(config.manufacturer.clone()),
            app_version: Some(config.software_version.clone()),
            os_version: (!config.os_version.is_empty()).then(|| config.os_version.clone()),
            ..Default::default()
        }),
        supported_voice_codecs: config.voice_codecs.clone(),
    }));
    wire.send(configure).await.ok()?;
    wait_for_message(wire, |m| {
        is_client(m, |m| matches!(m, FromClient::RemoteConfigure(_)))
    })
    .await?;
    let set_active = to_client(ToClient::RemoteSetActive(RemoteConfigureDone {}));
    wire.send(set_active).await.ok()?;
    let active = match wait_for_message(wire, |m| {
        is_client(m, |m| matches!(m, FromClient::RemoteSetActive(_)))
    })
    .await?
    .message_type
    {
        Some(FromClient::RemoteSetActive(active)) => active.active_features(),
        _ => 0,
    };

    let now = reported.borrow_and_update().clone();
    let start = to_client(ToClient::RemoteStart(RemoteStart {
        started: Some(now.is_on),
    }));
    let open = Open::new(shared);
    let session = shared.next_session.fetch_add(1, Ordering::Relaxed);
    wire.send(start).await.ok()?;
    let nothing = Reported::nothing(now.is_on);
    send_changes(wire, &nothing, &now, session).await.ok()?;
    Some((now, open, active, session))
}

/// Reads until a message for which `wanted` holds; `None` if the client closed the connection or
/// sent something that is not a message.
async fn wait_for_message(
    wire: &mut RemoteWire,
    wanted: impl Fn(&ClientMessage) -> bool,
) -> Option<ClientMessage> {
    loop {
        let message = wire.next().await?.ok()?;
        if wanted(&message) {
            return Some(message);
        }
    }
}

/// Sends what changed between `last` and `now` to session `session`.
async fn send_changes(
    wire: &mut RemoteWire,
    last: &Reported,
    now: &Reported,
    session: u64,
) -> Result<(), std::io::Error> {
    if now.is_on != last.is_on {
        wire.send(to_client(ToClient::RemoteStart(RemoteStart {
            started: Some(now.is_on),
        })))
        .await?;
    }
    if let Some(app) = now
        .app
        .as_ref()
        .filter(|app| now.app != last.app && !app.is_empty())
    {
        // No input field in focus: only the package is set.
        wire.send(to_client(ToClient::RemoteImeStartInput(
            RemoteImeStartInput {
                editor_info: Some(RemoteEditorInfo {
                    package_name: Some(app.clone()),
                    ..Default::default()
                }),
                extracted_text: None,
            },
        )))
        .await?;
    }
    if now.focus_changes != last.focus_changes {
        // Without a focused field only the package is set.
        let (editor_info, extracted_text) = match &now.field {
            Some(field) => (field.editor_info(), Some(field.extracted_text())),
            None => (
                RemoteEditorInfo {
                    package_name: now.app.clone(),
                    ..Default::default()
                },
                None,
            ),
        };
        wire.send(to_client(ToClient::RemoteImeStartInput(
            RemoteImeStartInput {
                editor_info: Some(editor_info),
                extracted_text,
            },
        )))
        .await?;
    } else if let (Some(field), Some(before)) = (&now.field, &last.field)
        && field.text_id != before.text_id
    {
        wire.send(to_client(ToClient::RemoteImeTextChanged(
            RemoteImeTextChanged {
                is_predicted: Some(field.edited_by == Some(session)),
                extracted_text: Some(field.extracted_text()),
            },
        )))
        .await?;
    }
    if now.keyboard != last.keyboard {
        wire.send(to_client(ToClient::RemoteImeVisibility(
            RemoteImeShowRequest {
                show: Some(now.keyboard),
                flags: None,
            },
        )))
        .await?;
    }
    if let Some(volume) = now.volume.as_ref().filter(|_| now.volume != last.volume) {
        wire.send(to_client(ToClient::RemoteSetVolumeLevel(volume_state(
            volume,
        ))))
        .await?;
    }
    Ok(())
}

/// The TV's volume message for `volume`; a level or mute state that is `None` is left out, as a
/// TV does for an output device without [`VolumeControl::Variable`].
fn volume_state(volume: &Volume) -> RemoteVolumeState {
    let number = |value: u32| i32::try_from(value).unwrap_or(i32::MAX);
    let control = match volume.control {
        VolumeControl::None => RemoteVolumeControl::None.into(),
        VolumeControl::Incremental => RemoteVolumeControl::Incremental.into(),
        VolumeControl::Variable => RemoteVolumeControl::Variable.into(),
        VolumeControl::Other(value) => value,
    };
    RemoteVolumeState {
        device_id: volume.device_id,
        device_type: Some(volume.device_type),
        device_name: Some(volume.device_name.clone()),
        volume_control: Some(control),
        volume_min: volume.min.map(number),
        volume_max: volume.max.map(number),
        volume_level: volume.level.map(number),
        volume_muted: volume.muted,
    }
}

/// Records a volume request of the client and applies it as a TV does ([`apply_volume`]), only
/// with the volume feature active. A change is reported to every open session.
fn change_volume(shared: &Shared, active: i32, message: &ClientMessage) {
    let request = match &message.message_type {
        Some(FromClient::RemoteSetVolumeLevel(set)) => VolumeRequest::Set {
            device_id: set.device_id,
            level: set.volume_level,
            muted: set.volume_muted,
        },
        Some(FromClient::RemoteAdjustVolumeLevel(adjust)) => VolumeRequest::Adjust {
            device_id: adjust.device_id,
            adjustment: adjust.adjustment.unwrap_or_default(),
        },
        _ => return,
    };
    shared
        .record
        .send_modify(|r| r.volume_requests.push(request));
    if active & VOLUME != 0 {
        shared.reported.send_if_modified(|reported| {
            reported
                .volume
                .as_mut()
                .is_some_and(|v| apply_volume(v, request))
        });
    }
}

/// Applies a volume request as a TV does: only for the current output device (silently ignored
/// otherwise), a level within the minimum and the maximum, one step for "raise" and "lower".
/// A level or mute state the TV does not report (`None`) is not changed. Returns whether the
/// volume changed.
fn apply_volume(volume: &mut Volume, request: VolumeRequest) -> bool {
    if volume.device_id.unwrap_or_default() != request.device_id() {
        return false;
    }
    let before = volume.clone();
    let (min, max) = (
        volume.min.unwrap_or_default(),
        volume.max.unwrap_or_default(),
    );
    let level = &mut volume.level;
    let muted = &mut volume.muted;
    match request {
        VolumeRequest::Set {
            level: new_level,
            muted: new_muted,
            ..
        } => {
            if let (Some(level), Some(new_level)) = (level.as_mut(), new_level) {
                *level = u32::try_from(new_level).unwrap_or_default().clamp(min, max);
            }
            if let (Some(muted), Some(new_muted)) = (muted.as_mut(), new_muted) {
                *muted = new_muted;
            }
        }
        VolumeRequest::Adjust { adjustment, .. } => match Adjustment::try_from(adjustment) {
            Ok(Adjustment::Raise) => {
                if let Some(level) = level.as_mut() {
                    *level = (*level + 1).min(max);
                }
            }
            Ok(Adjustment::Lower) => {
                if let Some(level) = level.as_mut() {
                    *level = level.saturating_sub(1).max(min);
                }
            }
            Ok(Adjustment::ToggleMute) => {
                if let Some(muted) = muted.as_mut() {
                    *muted = !*muted;
                }
            }
            Err(_) => {}
        },
    }
    *volume != before
}

/// Input method.
const IME: i32 = 1 << 2;

/// Records the client's text messages and applies them as a TV does
/// ([`SimulatedTv::focus_field`]), only with the input-method feature active. A change is
/// reported to every open session. Returns whether the client typed blind.
fn edit_text(shared: &Shared, session: u64, active: i32, message: &ClientMessage) -> bool {
    let granted = active & IME != 0;
    match &message.message_type {
        Some(FromClient::RemoteImeBatchEdit(batch)) if granted && batch.editor_info_id() == 0 => {
            // For no known field: typed as key events, into the field if one has the focus.
            let mut into_field = false;
            shared.reported.send_if_modified(|reported| {
                reported.field.as_mut().is_some_and(|field| {
                    into_field = true;
                    field.type_blind(batch)
                })
            });
            let record = BatchEdit {
                applied: !batch.edits.is_empty(),
                ..BatchEdit::of(batch)
            };
            shared.record.send_modify(|r| {
                if !into_field {
                    crate::text::type_blind(&mut r.typed_blind, batch);
                }
                r.batch_edits.push(record);
            });
            return true;
        }
        Some(FromClient::RemoteImeBatchEdit(batch)) => {
            let mut applied = None;
            shared.reported.send_if_modified(|reported| {
                let field = reported.field.as_mut().filter(|_| granted);
                let Some(field) = field else {
                    return false;
                };
                let before = field.text_id;
                applied = Some(field.apply(session, batch));
                field.text_id != before
            });
            let (record, actions) = applied.unwrap_or_else(|| (BatchEdit::of(batch), Vec::new()));
            shared.record.send_modify(|r| {
                r.batch_edits.push(record);
                r.editor_actions.extend(actions);
            });
        }
        Some(FromClient::RemoteImeKeyInject(key)) => {
            let key_code = key.key_code();
            let mut into_field = false;
            shared.reported.send_if_modified(|reported| {
                reported
                    .field
                    .as_mut()
                    .filter(|_| granted)
                    .is_some_and(|field| {
                        into_field = true;
                        field.type_key(key_code)
                    })
            });
            shared.record.send_modify(|r| {
                r.ime_keys.push(key_code);
                if granted && !into_field && key_code == RemoteKeyCode::KeycodeDel as i32 {
                    r.typed_blind.pop();
                }
            });
        }
        Some(FromClient::RemoteImeShowRequest(show)) => {
            let show = show.show();
            shared
                .record
                .send_modify(|r| r.keyboard_requests.push(show));
            if granted {
                shared.reported.send_if_modified(|reported| {
                    std::mem::replace(&mut reported.keyboard, show) != show
                });
            }
        }
        _ => {}
    }
    false
}

/// Records a key press or an app link.
fn record(shared: &Shared, message: &ClientMessage) {
    match &message.message_type {
        Some(FromClient::RemoteKeyInject(key)) => {
            shared.record.send_modify(|r| {
                r.keys.push(KeyPress {
                    key_code: key.key_code.unwrap_or_default(),
                    direction: key.direction.unwrap_or_default(),
                });
            });
        }
        Some(FromClient::RemoteAppLinkLaunchRequest(link)) => {
            shared.record.send_modify(|r| {
                r.app_links.push(link.app_link.clone().unwrap_or_default());
                r.app_launches.push(AppLaunchRequest {
                    app_link: link.app_link.clone(),
                    package_name: link.package_name.clone(),
                    redirect_to_play_store: link.redirect_to_play_store,
                    start_playback: link.start_playback,
                });
            });
        }
        _ => {}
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
        let answer = match message.payload {
            Some(Payload::PairingRequest(_)) => {
                shared.record.send_modify(|r| r.pairing_requests += 1);
                match mode {
                    PairingMode::Never => break,
                    PairingMode::Silent => continue,
                    PairingMode::Pairs => OuterMessage {
                        payload: Some(Payload::PairingRequestAck(PairingRequestAck::default())),
                        ..Default::default()
                    },
                }
            }
            _ if mode != PairingMode::Pairs => continue,
            Some(Payload::Options(_)) => OuterMessage {
                payload: Some(Payload::Options(PoloOptions::default())),
                ..Default::default()
            },
            Some(Payload::Configuration(_)) => {
                // The code is on the screen before the client learns that it is.
                secret = client
                    .as_deref()
                    .and_then(|client| show_code(&shared, client));
                OuterMessage {
                    payload: Some(Payload::ConfigurationAck(ConfigurationAck::default())),
                    ..Default::default()
                }
            }
            Some(Payload::Secret(sent)) => {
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
                    payload: Some(Payload::SecretAck(SecretAck { secret: Vec::new() })),
                    ..Default::default()
                }
            }
            _ => continue,
        };
        let shows_code = matches!(answer.payload, Some(Payload::ConfigurationAck(_)));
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
async fn close_wire<In: prost::Message + Default, Out: prost::Message>(wire: Wire<In, Out>) {
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, wire.close()).await;
}

/// Sleeps until the deadline, or forever without one.
async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A TV side whose client activated `active`, and its record.
    fn voice_tv(active: i32, config: &TvConfig) -> (VoiceTv, watch::Receiver<Record>) {
        let (record, seen) = watch::channel(Record::default());
        (VoiceTv::new(active, config, record), seen)
    }

    /// A "voice begin" at 16 kHz; `None` leaves a value unset.
    fn begin(
        session_id: i32,
        channel_config: Option<i32>,
        audio_format: Option<i32>,
    ) -> ClientMessage {
        ClientMessage {
            message_type: Some(FromClient::RemoteVoiceBegin(RemoteVoiceBegin {
                session_id: Some(session_id),
                sample_rate: Some(16_000),
                channel_config,
                audio_format,
                codec: None,
            })),
        }
    }

    fn search() -> ClientMessage {
        ClientMessage {
            message_type: Some(FromClient::RemoteKeyInject(
                androidtv_remote::proto::remote::RemoteKeyInject {
                    key_code: Some(84),
                    direction: Some(3),
                },
            )),
        }
    }

    /// The error code of the reactions and whether the TV closes the connection.
    fn error_of(reactions: &[Reaction]) -> Option<(i32, bool)> {
        let code = reactions.iter().find_map(|r| match r {
            Reaction::Send(msg) => match &msg.message_type {
                Some(ToClient::RemoteError(e)) => e.code,
                _ => None,
            },
            Reaction::Close => None,
        })?;
        Some((code, reactions.iter().any(|r| matches!(r, Reaction::Close))))
    }

    #[test]
    fn an_invalid_channel_configuration_or_audio_format_is_an_invalid_argument_and_closes() {
        let config = TvConfig::default();
        for (channel, format) in [(12, 2), (16, 1), (1, 16)] {
            let (mut tv, seen) = voice_tv(TV_FEATURES, &config);
            tv.on_message(search());
            let reactions = tv.on_message(begin(1, Some(channel), Some(format)));
            assert_eq!(error_of(&reactions), Some((7, true)), "{channel} {format}");
            assert!(tv.closing);
            assert!(seen.borrow().voice_begins.is_empty());
        }
        // Not set is the default, mono and 16-bit.
        let (mut tv, seen) = voice_tv(TV_FEATURES, &config);
        tv.on_message(search());
        assert!(tv.on_message(begin(1, None, None)).is_empty());
        assert_eq!(seen.borrow().voice_begins.len(), 1);
    }

    #[test]
    fn session_0_and_voice_without_the_feature_are_invalid_arguments() {
        let config = TvConfig::default();
        let (mut tv, _) = voice_tv(TV_FEATURES, &config);
        assert_eq!(
            error_of(&tv.on_message(begin(0, Some(16), Some(2)))),
            Some((7, true))
        );
        let (mut tv, _) = voice_tv(TV_FEATURES & !VOICE, &config);
        assert!(
            tv.on_message(search()).is_empty(),
            "no request without voice"
        );
        assert_eq!(
            error_of(&tv.on_message(begin(1, Some(16), Some(2)))),
            Some((7, true))
        );
    }

    #[test]
    fn a_begin_for_another_session_is_answered_with_its_end() {
        let config = TvConfig::default();
        let (mut tv, _) = voice_tv(TV_FEATURES, &config);
        tv.on_message(search());
        let reactions = tv.on_message(begin(5, Some(16), Some(2)));
        let [Reaction::Send(end)] = &reactions[..] else {
            panic!("one message");
        };
        let Some(ToClient::RemoteVoiceEnd(end)) = &end.message_type else {
            panic!("field 31");
        };
        assert_eq!(end.session_id, Some(5));
        assert!(!tv.closing);
    }

    #[test]
    fn push_to_talk_starts_or_is_rejected_with_code_8_and_the_connection_stays() {
        let config = TvConfig::default();
        let (mut tv, seen) = voice_tv(TV_FEATURES, &config);
        assert!(tv.on_message(begin(-1, Some(16), Some(2))).is_empty());
        assert_eq!(seen.borrow().voice_begins[0].session_id, -1);
        let refusing = TvConfig {
            push_to_talk_starts: false,
            ..TvConfig::default()
        };
        let (mut tv, seen) = voice_tv(TV_FEATURES, &refusing);
        assert_eq!(
            error_of(&tv.on_message(begin(-1, Some(16), Some(2)))),
            Some((8, false))
        );
        assert!(!tv.closing);
        assert_eq!(seen.borrow().errors, [8]);
        // Without the feature it is an invalid argument.
        let (mut tv, _) = voice_tv(TV_FEATURES & !PTT_ASSISTANT, &config);
        assert_eq!(
            error_of(&tv.on_message(begin(-1, Some(16), Some(2)))),
            Some((7, true))
        );
    }

    /// Speakers at 5 of 2 to 10.
    fn speakers() -> Volume {
        Volume {
            level: Some(5),
            max: Some(10),
            min: Some(2),
            control: VolumeControl::Variable,
            device_id: Some(4),
            device_type: 2,
            device_name: "Speaker".to_owned(),
            muted: Some(false),
        }
    }

    fn set(device_id: Option<i32>, level: Option<i32>, muted: Option<bool>) -> VolumeRequest {
        VolumeRequest::Set {
            device_id,
            level,
            muted,
        }
    }

    fn adjust(device_id: Option<i32>, adjustment: Adjustment) -> VolumeRequest {
        VolumeRequest::Adjust {
            device_id,
            adjustment: adjustment as i32,
        }
    }

    #[test]
    fn a_volume_request_is_applied_to_its_output_device_only() {
        let me = Some(4);
        // (request, level and muted after it, or None when nothing changes)
        let cases = [
            (set(me, Some(7), None), Some((7, false))),
            (set(me, None, Some(true)), Some((5, true))),
            (set(me, Some(8), Some(true)), Some((8, true))),
            (set(me, Some(50), None), Some((10, false))),
            (set(me, Some(0), None), Some((2, false))),
            (set(me, Some(-3), None), Some((2, false))),
            (set(me, Some(5), Some(false)), None),
            (set(me, None, None), None),
            (adjust(me, Adjustment::Raise), Some((6, false))),
            (adjust(me, Adjustment::Lower), Some((4, false))),
            (adjust(me, Adjustment::ToggleMute), Some((5, true))),
            (set(Some(9), Some(7), None), None),
            (set(None, Some(7), None), None),
            (adjust(Some(9), Adjustment::Raise), None),
            (adjust(None, Adjustment::ToggleMute), None),
        ];
        for (request, after) in cases {
            let mut volume = speakers();
            let changed = apply_volume(&mut volume, request);
            assert_eq!(changed, after.is_some(), "{request:?}");
            let (level, muted) = after.unwrap_or((5, false));
            assert_eq!(
                (volume.level, volume.muted),
                (Some(level), Some(muted)),
                "{request:?}"
            );
        }
    }

    #[test]
    fn steps_stop_at_the_ends_of_the_range() {
        let mut top = Volume {
            level: Some(10),
            ..speakers()
        };
        assert!(!apply_volume(&mut top, adjust(Some(4), Adjustment::Raise)));
        let mut bottom = Volume {
            level: Some(2),
            ..speakers()
        };
        assert!(!apply_volume(
            &mut bottom,
            adjust(Some(4), Adjustment::Lower)
        ));
    }

    #[test]
    fn a_device_left_out_matches_a_state_without_one() {
        let mut volume = Volume {
            device_id: None,
            ..speakers()
        };
        assert!(apply_volume(&mut volume, set(None, Some(7), None)));
        assert!(apply_volume(&mut volume, set(Some(0), Some(8), None)));
        assert!(!apply_volume(&mut volume, set(Some(4), Some(9), None)));
    }

    #[test]
    fn a_level_and_mute_state_that_are_not_reported_stay_unknown() {
        let mut receiver = Volume {
            control: VolumeControl::Incremental,
            level: None,
            max: None,
            min: None,
            muted: None,
            ..speakers()
        };
        for request in [
            set(Some(4), Some(7), Some(true)),
            adjust(Some(4), Adjustment::Raise),
            adjust(Some(4), Adjustment::ToggleMute),
        ] {
            assert!(!apply_volume(&mut receiver, request), "{request:?}");
        }
        let state = volume_state(&receiver);
        assert_eq!(
            (
                state.volume_level,
                state.volume_min,
                state.volume_max,
                state.volume_muted
            ),
            (None, None, None, None)
        );
    }
}
