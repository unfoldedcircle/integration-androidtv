//! A simulated NVIDIA SHIELD remote service (design D12 of the change shield-protocol), built
//! on the message definitions of the crate `shield-remote`.
//!
//! It reads as the SHIELD does: every TLS record it receives is one chunk, and every chunk is
//! one message unless an announcement came before. A client that puts two messages into one
//! write, or splits one, is therefore misread here as it would be on a SHIELD. It closes the
//! connection where the SHIELD does, pairs with a code the test reads, issues identities,
//! answers host information, the app list and launches, pushes app reports, echoes round-trip
//! messages, and records what it received. On request it serves the banners of its apps over
//! HTTP, on a port of its own for each list and report ([`crate::banners`]).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use prost::Message;
use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair, PKCS_RSA_SHA256, RsaKeySize};
use rustls::crypto::{
    CryptoProvider, WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{
    DigitallySignedStruct, DistinguishedName as TlsName, ServerConfig, ServerConnection,
    SignatureScheme,
};
use shield_remote::core::framing::ANNOUNCE_ABOVE;
use shield_remote::core::message::service_of;
use shield_remote::proto::shield::{
    AccessLevel, App, AppList, AppsCommand, AppsMessage, AuthCommand, AuthMessage, Envelope, Hello,
    HostInfo, HostInfoCommand, HostInfoMessage, Launch, LaunchResult, PairingCode, PairingResult,
    PairingStatus,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, watch};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::Instant;

use crate::banners::{self, BANNER_IDLE, Banner};

/// The services real SHIELDs offer: capability bits 1, 2, 4, 16, 64, 128, 512, 1024, 2048,
/// 4096, 8192 and 65536.
pub const SHIELD_SERVICES: i32 = 81_623;

/// The port the SHIELD reports in its host information, whatever port the simulator listens on.
pub const SHIELD_PORT: i32 = 8987;

/// Capability bit: host information (service 11).
const HOST_INFO: i32 = 64;
/// Capability bit: announcements of long messages.
const FRAMING: i32 = 128;
/// Capability bit: reports of expired and replaced codes.
const CODE_EXPIRY: i32 = 512;
/// Capability bit: apps (service 1009).
const APPS: i32 = 8192;

/// The host of a banner address that is not the SHIELD's: nothing answers there.
pub const OTHER_HOST: &str = "192.0.2.99";

/// Service numbers.
const SERVICE_HELLO: i32 = 1;
const SERVICE_AUTH: i32 = 10;
const SERVICE_HOST_INFO: i32 = 11;
const SERVICE_VOLUME: i32 = 1008;
const SERVICE_APPS: i32 = 1009;

/// Access levels.
const LEVEL_NONE: i32 = 1;
const LEVEL_FULL: i32 = 1000;

/// How long a port waits after a failed accept before it accepts again.
const ACCEPT_RETRY: Duration = Duration::from_millis(10);

/// The pause between the parts of a split write, so that the client reads them apart. Far below
/// the client's quiet time of 100 ms.
const SPLIT_PAUSE: Duration = Duration::from_millis(2);

/// What the simulated SHIELD is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShieldConfig {
    /// Its name, in the access level and the host information.
    pub name: String,
    /// The address in its host information.
    pub address: String,
    /// The device identifier in its host information.
    pub device_id: String,
    /// The ABIs in its host information.
    pub abis: Vec<String>,
    /// The capability bits of the services it runs ([`SHIELD_SERVICES`] by default). Without bit
    /// 64 it closes a connection that asks for host information, without bit 8192 one that uses
    /// the apps service.
    pub services: i32,
    /// The apps it lists at the start, in order, duplicates included; a test changes them with
    /// [`SimulatedShield::set_apps`]. An empty list is not sent at all.
    pub apps: Vec<App>,
    /// How long a code is shown before it expires (60 s on a SHIELD).
    pub code_lifetime: Duration,
    /// Whether it sends a message of the volume service (1008), which the client does not use,
    /// right after the access level of an authorised connection.
    pub volume_report: bool,
    /// Whether it serves the banners of its apps: each list and report then names them on a
    /// banner server of its own ([`crate::banners`]); otherwise an app keeps the banner address
    /// it was given, and nothing serves it.
    pub banners: bool,
}

impl Default for ShieldConfig {
    /// A SHIELD named "SHIELD" with the services of real SHIELDs, three apps and a code lifetime
    /// of 60 seconds.
    fn default() -> Self {
        Self {
            name: "SHIELD".to_owned(),
            address: "192.168.1.20".to_owned(),
            device_id: "0123456789abcdef".to_owned(),
            abis: vec![
                "arm64-v8a".to_owned(),
                "armeabi-v7a".to_owned(),
                "armeabi".to_owned(),
            ],
            services: SHIELD_SERVICES,
            apps: vec![
                app("com.google.android.youtube.tv", "YouTube"),
                app("com.netflix.ninja", "Netflix"),
                app("org.xbmc.kodi", "Kodi"),
            ],
            code_lifetime: Duration::from_secs(60),
            volume_report: false,
            banners: false,
        }
    }
}

/// An app with `package` and `name`, a video app for TV, enabled, with a banner address.
#[must_use]
pub fn app(package: &str, name: &str) -> App {
    App {
        package: package.to_owned(),
        name: name.to_owned(),
        category: 8,
        banner_url: format!("http://192.168.1.20:40123/{package}"),
        enabled: true,
        tv_app: true,
    }
}

/// How the simulator answers a launch of a package (task 3.1 of the change shield-apps).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchAnswer {
    /// The app was started.
    Started,
    /// No such app.
    NoSuchApp,
    /// No answer at all.
    NoAnswer,
}

/// How the simulator writes its messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WriteMode {
    /// Each message (and each announcement) in a write of its own, as the SHIELD does.
    #[default]
    Whole,
    /// Each write cut into parts of this many bytes, each part written and flushed on its own.
    Split(usize),
    /// Everything it answers to one message (an announcement and its message, the access level
    /// and a following message) in one write.
    Joined,
}

/// Why the simulator closed a connection, as a SHIELD would.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    /// A message to this service before the greeting.
    BeforeHello(i32),
    /// A message to this protected service without authorisation.
    NotAuthorised(i32),
    /// A message to this service, which it does not run.
    NotRunning(i32),
}

/// A message the simulator took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    /// The service, as the SHIELD reads it: field 3, else field 1.
    pub service: i32,
    /// The payload.
    pub payload: Vec<u8>,
    /// Whether an announcement came before it.
    pub announced: bool,
}

/// What happened at the simulator since it started.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShieldRecord {
    /// Connections whose TLS handshake completed.
    pub connections: usize,
    /// Connections open now.
    pub open: usize,
    /// Every chunk read, in order: the content of one TLS record each.
    pub chunks: Vec<Vec<u8>>,
    /// Every message taken (round-trip messages without a payload excepted), in order.
    pub messages: Vec<Received>,
    /// Greetings: the client's name and capabilities.
    pub hellos: Vec<(String, i32)>,
    /// Chunks that did not parse as a message; only logged by a SHIELD.
    pub unparsed: usize,
    /// Announced messages dropped because more bytes came than announced.
    pub dropped: usize,
    /// Round-trip messages answered.
    pub round_trips: usize,
    /// Why the simulator closed connections.
    pub closed: Vec<Closed>,
    /// Successful pairings.
    pub pairings: usize,
    /// Packages asked to launch.
    pub launches: Vec<String>,
    /// Unpair requests on a connection with a client certificate.
    pub unpairs: usize,
    /// Unpair requests on a connection without a client certificate.
    pub unpairs_without_certificate: usize,
    /// The banner servers started, one per list and per report, by port.
    pub banner_ports: Vec<u16>,
    /// The paths requested from the banner servers (the package, without the `/`), in order.
    pub banner_requests: Vec<String>,
}

/// A key and certificate as the SHIELD issues them at pairing.
#[derive(Clone)]
pub struct IssuedIdentity {
    /// The private key, PKCS#8 DER.
    pub private_key: Vec<u8>,
    /// The certificate, X.509 DER.
    pub certificate: Vec<u8>,
}

impl std::fmt::Debug for IssuedIdentity {
    /// Without the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("IssuedIdentity { .. }")
    }
}

/// Creates a client identity as the SHIELD does at pairing: an RSA key of 2048 bits and a
/// self-signed SHA256withRSA certificate valid for ten years.
///
/// # Panics
///
/// If the key or the certificate cannot be generated, which does not happen.
#[must_use]
pub fn issue_identity() -> IssuedIdentity {
    let key = KeyPair::generate_rsa_for(&PKCS_RSA_SHA256, RsaKeySize::_2048).expect("RSA key");
    let mut params = CertificateParams::default();
    let mut subject = DistinguishedName::new();
    subject.push(DnType::CommonName, "remote client");
    params.distinguished_name = subject;
    params.not_before = rcgen::date_time_ymd(2026, 1, 1);
    params.not_after = rcgen::date_time_ymd(2036, 1, 1);
    let certificate = params.self_signed(&key).expect("certificate");
    IssuedIdentity {
        private_key: key.serialize_der(),
        certificate: certificate.der().to_vec(),
    }
}

/// What the connections tell each other.
#[derive(Debug, Clone)]
enum Push {
    /// A pairing result for the connection that showed the code.
    PairingEnded {
        connection: u64,
        status: PairingStatus,
        message: &'static str,
    },
    /// An app report for every authorised connection that greeted with bit 8192.
    App { command: AppsCommand, app: App },
}

/// The code shown on the TV.
#[derive(Debug, Clone)]
struct Code {
    code: String,
    connection: u64,
    expires: Instant,
}

/// What the simulator changes while it runs.
#[derive(Debug, Default)]
struct State {
    /// Issued certificates (DER) by client identifier.
    identities: HashMap<String, Vec<u8>>,
    code: Option<Code>,
    codes_shown: u32,
    next_connection: u64,
    write_mode: WriteMode,
    silent: bool,
    launches_unanswered: bool,
    fail_next_identity: bool,
    /// The apps it lists and starts; the configured ones until a test sets others.
    apps: Vec<App>,
    /// The answer to a launch of a package, where a test chose one.
    launch_answers: HashMap<String, LaunchAnswer>,
    /// The banner of a package, where a test chose one; [`Banner::default`] otherwise.
    banners: HashMap<String, Banner>,
}

struct Shared {
    config: ShieldConfig,
    state: Mutex<State>,
    record: watch::Sender<ShieldRecord>,
    pushes: broadcast::Sender<Push>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A SHIELD remote service on the loopback interface. Dropping it closes every connection.
pub struct SimulatedShield {
    port: u16,
    certificate: CertificateDer<'static>,
    shared: Arc<Shared>,
    task: JoinHandle<()>,
}

impl std::fmt::Debug for SimulatedShield {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SimulatedShield")
            .field("config", &self.shared.config)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

impl SimulatedShield {
    /// Starts the SHIELD on a free port of `127.0.0.1`.
    ///
    /// # Panics
    ///
    /// If no loopback port can be bound.
    pub async fn start(config: ShieldConfig) -> Self {
        let (certificate, server_config) = server_config(&config.name);
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("address").port();
        let state = State {
            apps: config.apps.clone(),
            ..State::default()
        };
        let shared = Arc::new(Shared {
            config,
            state: Mutex::new(state),
            record: watch::channel(ShieldRecord::default()).0,
            pushes: broadcast::channel(64).0,
        });
        let task = tokio::spawn(accept_loop(
            listener,
            Arc::new(server_config),
            Arc::clone(&shared),
        ));
        Self {
            port,
            certificate,
            shared,
            task,
        }
    }

    /// The address it listens on.
    #[must_use]
    pub fn address(&self) -> &'static str {
        "127.0.0.1"
    }

    /// The port it listens on.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The certificate it presents.
    #[must_use]
    pub fn certificate(&self) -> &CertificateDer<'static> {
        &self.certificate
    }

    /// What it was started with.
    #[must_use]
    pub fn config(&self) -> &ShieldConfig {
        &self.shared.config
    }

    /// The code shown on the TV now, if any.
    #[must_use]
    pub fn shown_code(&self) -> Option<String> {
        self.shared
            .state()
            .code
            .as_ref()
            .map(|code| code.code.clone())
    }

    /// The client identifiers it has a certificate for.
    #[must_use]
    pub fn paired_clients(&self) -> Vec<String> {
        let mut clients: Vec<String> = self.shared.state().identities.keys().cloned().collect();
        clients.sort();
        clients
    }

    /// Forgets every issued certificate, as a factory reset does. Open connections keep their
    /// level.
    pub fn forget_identities(&self) {
        self.shared.state().identities.clear();
    }

    /// How it writes from now on.
    pub fn set_write_mode(&self, mode: WriteMode) {
        self.shared.state().write_mode = mode;
    }

    /// Whether it writes nothing at all, not even the echo of a round-trip message.
    pub fn set_silent(&self, silent: bool) {
        self.shared.state().silent = silent;
    }

    /// Whether it leaves launches unanswered.
    pub fn set_launches_unanswered(&self, unanswered: bool) {
        self.shared.state().launches_unanswered = unanswered;
    }

    /// How it answers a launch of `package` from now on. Without an answer chosen, a package of
    /// its apps is started and any other one is no such app.
    pub fn set_launch_answer(&self, package: &str, answer: LaunchAnswer) {
        self.shared
            .state()
            .launch_answers
            .insert(package.to_owned(), answer);
    }

    /// The apps it lists and starts from now on, in order; nothing is reported. An empty list is
    /// not sent at all.
    pub fn set_apps(&self, apps: Vec<App>) {
        self.shared.state().apps = apps;
    }

    /// The apps it lists now.
    #[must_use]
    pub fn apps(&self) -> Vec<App> {
        self.shared.state().apps.clone()
    }

    /// The banner of `package` from now on, in the lists and reports that follow and on the
    /// servers that run.
    pub fn set_banner(&self, package: &str, banner: Banner) {
        self.shared
            .state()
            .banners
            .insert(package.to_owned(), banner);
    }

    /// Issues an identity under `client_id` as a pairing does, without a code: a connection
    /// that presents it is authorised. A pairing under the same identifier replaces it.
    #[must_use]
    pub fn issue_for(&self, client_id: &str) -> IssuedIdentity {
        let identity = issue_identity();
        self.shared
            .state()
            .identities
            .insert(client_id.to_owned(), identity.certificate.clone());
        identity
    }

    /// The next correct code makes it fail to create the identity (result 3).
    pub fn fail_next_identity(&self) {
        self.shared.state().fail_next_identity = true;
    }

    /// Reports an installed app to every authorised client that greeted with bit 8192.
    pub fn report_app_added(&self, app: App) {
        let _ = self.shared.pushes.send(Push::App {
            command: AppsCommand::AppAdded,
            app,
        });
    }

    /// Reports an updated app, as [`SimulatedShield::report_app_added`].
    pub fn report_app_updated(&self, app: App) {
        let _ = self.shared.pushes.send(Push::App {
            command: AppsCommand::AppUpdated,
            app,
        });
    }

    /// Reports an update of an app as a SHIELD may do it: the app removed, then added again,
    /// each to every authorised client that greeted with bit 8192.
    pub fn report_app_replaced(&self, app: App) {
        self.report_app_removed(&app.package);
        self.report_app_added(app);
    }

    /// Reports a removed app with only its package, as [`SimulatedShield::report_app_added`].
    pub fn report_app_removed(&self, package: &str) {
        let _ = self.shared.pushes.send(Push::App {
            command: AppsCommand::AppRemoved,
            app: App {
                package: package.to_owned(),
                ..App::default()
            },
        });
    }

    /// What happened so far.
    #[must_use]
    pub fn record(&self) -> ShieldRecord {
        self.shared.record.borrow().clone()
    }

    /// Waits until what happened satisfies `condition`, and returns it. Wrap it in a timeout.
    ///
    /// # Panics
    ///
    /// Never: the simulator holds the record while it lives.
    pub async fn wait_for(&self, condition: impl FnMut(&ShieldRecord) -> bool) -> ShieldRecord {
        let mut record = self.shared.record.subscribe();
        let seen = record
            .wait_for(condition)
            .await
            .expect("the SHIELD is alive");
        seen.clone()
    }
}

impl Drop for SimulatedShield {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The SHIELD's self-signed certificate and its TLS configuration: it asks for a client
/// certificate, takes any, and does not require one.
fn server_config(name: &str) -> (CertificateDer<'static>, ServerConfig) {
    let key = KeyPair::generate_rsa_for(&PKCS_RSA_SHA256, RsaKeySize::_2048).expect("RSA key");
    let mut params = CertificateParams::default();
    let mut subject = DistinguishedName::new();
    subject.push(DnType::CommonName, name);
    params.distinguished_name = subject;
    let certificate = params.self_signed(&key).expect("certificate").der().clone();
    let provider: Arc<CryptoProvider> = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = OptionalClient {
        algorithms: provider.signature_verification_algorithms,
    };
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("protocol versions")
        .with_client_cert_verifier(Arc::new(verifier))
        .with_single_cert(
            vec![certificate.clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
        )
        .expect("server configuration");
    (certificate, config)
}

/// Asks for a client certificate, accepts any and requires none.
#[derive(Debug)]
struct OptionalClient {
    algorithms: WebPkiSupportedAlgorithms,
}

impl ClientCertVerifier for OptionalClient {
    fn root_hint_subjects(&self) -> &[TlsName] {
        &[]
    }

    fn client_auth_mandatory(&self) -> bool {
        false
    }

    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

async fn accept_loop(listener: TcpListener, config: Arc<ServerConfig>, shared: Arc<Shared>) {
    let mut connections = JoinSet::new();
    loop {
        let tcp = match listener.accept().await {
            Ok((tcp, _)) => tcp,
            Err(_) => {
                tokio::time::sleep(ACCEPT_RETRY).await;
                continue;
            }
        };
        while connections.try_join_next().is_some() {}
        let config = Arc::clone(&config);
        let shared = Arc::clone(&shared);
        connections.spawn(async move {
            if let Ok(stream) = RecordStream::accept(tcp, config).await {
                serve(shared, stream).await;
            }
        });
    }
}

/// A TLS server connection read one record at a time, as the SHIELD reads: each record that
/// carries data is one chunk.
struct RecordStream {
    tcp: TcpStream,
    tls: ServerConnection,
    /// Received bytes that do not make a complete record yet.
    raw: Vec<u8>,
    /// Chunks read during the handshake.
    pending: VecDeque<Vec<u8>>,
    closed: bool,
}

/// The header of a TLS record: type, version and length.
const RECORD_HEADER: usize = 5;

impl RecordStream {
    async fn accept(tcp: TcpStream, config: Arc<ServerConfig>) -> std::io::Result<Self> {
        let tls = ServerConnection::new(config).map_err(std::io::Error::other)?;
        let mut stream = Self {
            tcp,
            tls,
            raw: Vec::new(),
            pending: VecDeque::new(),
            closed: false,
        };
        while stream.tls.is_handshaking() {
            stream.flush().await?;
            if !stream.tls.is_handshaking() {
                break;
            }
            let chunks = stream.read_tcp().await?;
            if stream.closed {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            stream.pending.extend(chunks);
        }
        stream.flush().await?;
        Ok(stream)
    }

    /// The client certificate of the connection, if it presented one.
    fn client_certificate(&self) -> Option<Vec<u8>> {
        self.tls
            .peer_certificates()
            .and_then(<[_]>::first)
            .map(|certificate| certificate.to_vec())
    }

    /// The chunks of the next read: one per record that carries data. `None` once the client
    /// closed. Cancel-safe: it waits only for the read from TCP.
    async fn read_chunks(&mut self) -> std::io::Result<Option<Vec<Vec<u8>>>> {
        if !self.pending.is_empty() {
            return Ok(Some(self.pending.drain(..).collect()));
        }
        if self.closed {
            return Ok(None);
        }
        let chunks = self.read_tcp().await?;
        if chunks.is_empty() && self.closed {
            return Ok(None);
        }
        Ok(Some(chunks))
    }

    /// Reads once from TCP and feeds each complete record to TLS on its own.
    async fn read_tcp(&mut self) -> std::io::Result<Vec<Vec<u8>>> {
        let mut buf = vec![0u8; 32 * 1024];
        let n = self.tcp.read(&mut buf).await?;
        if n == 0 {
            self.closed = true;
            return Ok(Vec::new());
        }
        self.raw.extend_from_slice(&buf[..n]);
        let mut chunks = Vec::new();
        while self.raw.len() >= RECORD_HEADER {
            let len = usize::from(u16::from_be_bytes([self.raw[3], self.raw[4]]));
            if self.raw.len() < RECORD_HEADER + len {
                break;
            }
            let record: Vec<u8> = self.raw.drain(..RECORD_HEADER + len).collect();
            self.tls.read_tls(&mut record.as_slice())?;
            let state = self
                .tls
                .process_new_packets()
                .map_err(std::io::Error::other)?;
            let mut chunk = vec![0u8; state.plaintext_bytes_to_read()];
            if !chunk.is_empty() {
                self.tls.reader().read_exact(&mut chunk)?;
                chunks.push(chunk);
            }
            if state.peer_has_closed() {
                self.closed = true;
                break;
            }
        }
        Ok(chunks)
    }

    /// Writes what TLS has to send.
    async fn flush(&mut self) -> std::io::Result<()> {
        while self.tls.wants_write() {
            let mut out = Vec::new();
            self.tls.write_tls(&mut out)?;
            self.tcp.write_all(&out).await?;
        }
        self.tcp.flush().await
    }

    /// Writes `data` as one write of the application.
    async fn write(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.tls.writer().write_all(data)?;
        self.flush().await
    }
}

/// Counts an open connection in the record while it lives.
struct Open(Arc<Shared>);

impl Open {
    fn new(shared: &Arc<Shared>) -> Self {
        shared.record.send_modify(|r| {
            r.connections += 1;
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

/// One connection to the simulator.
struct Connection {
    id: u64,
    shared: Arc<Shared>,
    certificate: Option<Vec<u8>>,
    /// The capability bits of the client's greeting, once it greeted.
    capabilities: Option<i32>,
    authorised: bool,
    /// An announced message being collected: its length and the bytes so far.
    announced: Option<(usize, Vec<u8>)>,
}

/// What to do after a chunk.
enum Next {
    /// Write these and go on.
    Write(Vec<Vec<u8>>),
    /// Close the connection.
    Close,
}

async fn serve(shared: Arc<Shared>, mut stream: RecordStream) {
    let _open = Open::new(&shared);
    let mut pushes = shared.pushes.subscribe();
    let mut connection = Connection {
        id: {
            let mut state = shared.state();
            state.next_connection += 1;
            state.next_connection
        },
        certificate: stream.client_certificate(),
        shared: Arc::clone(&shared),
        capabilities: None,
        authorised: false,
        announced: None,
    };
    loop {
        if stream.flush().await.is_err() {
            return;
        }
        let expiry = connection.code_expiry();
        let (writes, close) = tokio::select! {
            chunks = stream.read_chunks() => match chunks {
                Ok(Some(chunks)) => connection.on_chunks(chunks),
                Ok(None) | Err(_) => return,
            },
            push = pushes.recv() => match push {
                Ok(push) => (connection.on_push(push), false),
                Err(broadcast::error::RecvError::Lagged(_)) => (Vec::new(), false),
                Err(broadcast::error::RecvError::Closed) => return,
            },
            () = sleep_until(expiry) => (connection.on_expiry(), false),
        };
        if !writes.is_empty() && connection.write(&mut stream, writes).await.is_err() {
            return;
        }
        if close {
            // The SHIELD drops the connection without a TLS close.
            return;
        }
    }
}

impl Connection {
    fn record(&self, change: impl FnOnce(&mut ShieldRecord)) {
        self.shared.record.send_modify(change);
    }

    fn capabilities(&self) -> i32 {
        self.capabilities.unwrap_or(0)
    }

    /// When the code this connection asked for expires.
    fn code_expiry(&self) -> Option<Instant> {
        self.shared
            .state()
            .code
            .as_ref()
            .filter(|code| code.connection == self.id)
            .map(|code| code.expires)
    }

    /// The writes of one message as the SHIELD makes them: announced when longer than 2048
    /// bytes, to a client that greeted with bit 128.
    fn message(&self, service: i32, payload: Vec<u8>) -> Vec<Vec<u8>> {
        let bytes = Envelope {
            service,
            payload,
            service_number: service,
            ..Envelope::default()
        }
        .encode_to_vec();
        if bytes.len() > ANNOUNCE_ABOVE && self.capabilities() & FRAMING != 0 {
            let announcement = Envelope {
                size: i32::try_from(bytes.len()).expect("small"),
                ..Envelope::default()
            }
            .encode_to_vec();
            vec![announcement, bytes]
        } else {
            vec![bytes]
        }
    }

    /// Writes as the write mode says; nothing while silent.
    async fn write(&self, stream: &mut RecordStream, writes: Vec<Vec<u8>>) -> std::io::Result<()> {
        let (silent, mode) = {
            let state = self.shared.state();
            (state.silent, state.write_mode)
        };
        if silent {
            return Ok(());
        }
        match mode {
            WriteMode::Whole => {
                for write in writes {
                    stream.write(&write).await?;
                }
            }
            WriteMode::Joined => stream.write(&writes.concat()).await?,
            WriteMode::Split(size) => {
                for write in writes {
                    for part in write.chunks(size.max(1)) {
                        stream.write(part).await?;
                        tokio::time::sleep(SPLIT_PAUSE).await;
                    }
                }
            }
        }
        Ok(())
    }

    /// The writes for the chunks of one read, and whether to close afterwards.
    fn on_chunks(&mut self, chunks: Vec<Vec<u8>>) -> (Vec<Vec<u8>>, bool) {
        let mut writes = Vec::new();
        for chunk in chunks {
            match self.on_chunk(chunk) {
                Next::Write(more) => writes.extend(more),
                Next::Close => return (writes, true),
            }
        }
        (writes, false)
    }

    fn on_chunk(&mut self, chunk: Vec<u8>) -> Next {
        self.record(|r| r.chunks.push(chunk.clone()));
        let (bytes, announced) = match self.announced.take() {
            Some((size, mut collected)) => {
                collected.extend_from_slice(&chunk);
                if collected.len() < size {
                    self.announced = Some((size, collected));
                    return Next::Write(Vec::new());
                }
                if collected.len() > size {
                    self.record(|r| r.dropped += 1);
                    return Next::Write(Vec::new());
                }
                (collected, true)
            }
            None => (chunk, false),
        };
        let Ok(envelope) = Envelope::decode(bytes.as_slice()) else {
            self.record(|r| r.unparsed += 1);
            return Next::Write(Vec::new());
        };
        let service = service_of(&envelope);
        if !announced
            && envelope.size > 0
            && service == 0
            && envelope.payload.is_empty()
            && envelope.timestamp == 0
        {
            self.announced = Some((
                usize::try_from(envelope.size).expect("positive"),
                Vec::new(),
            ));
            return Next::Write(Vec::new());
        }
        let mut writes = Vec::new();
        if envelope.timestamp != 0 {
            self.record(|r| r.round_trips += 1);
            if envelope.payload.is_empty() && service == 0 {
                // Sent back byte for byte.
                return Next::Write(vec![bytes]);
            }
            writes.push(
                Envelope {
                    timestamp: envelope.timestamp,
                    ..Envelope::default()
                }
                .encode_to_vec(),
            );
        }
        self.record(|r| {
            r.messages.push(Received {
                service,
                payload: envelope.payload.clone(),
                announced,
            });
        });
        if self.capabilities.is_none() && service != SERVICE_HELLO {
            self.record(|r| r.closed.push(Closed::BeforeHello(service)));
            return Next::Close;
        }
        if !self.authorised && !matches!(service, 1 | 2 | SERVICE_AUTH | SERVICE_HOST_INFO) {
            self.record(|r| r.closed.push(Closed::NotAuthorised(service)));
            return Next::Close;
        }
        let services = self.shared.config.services;
        let running = match service {
            SERVICE_HELLO | SERVICE_AUTH => true,
            SERVICE_HOST_INFO => services & HOST_INFO != 0,
            SERVICE_APPS => services & APPS != 0,
            _ => false,
        };
        if !running {
            self.record(|r| r.closed.push(Closed::NotRunning(service)));
            return Next::Close;
        }
        let payload = envelope.payload.as_slice();
        writes.extend(match service {
            SERVICE_HELLO => self.on_hello(payload),
            SERVICE_AUTH => self.on_auth(payload),
            SERVICE_HOST_INFO => self.on_host_info(payload),
            _ => self.on_apps(payload),
        });
        Next::Write(writes)
    }

    fn on_hello(&mut self, payload: &[u8]) -> Vec<Vec<u8>> {
        if self.capabilities.is_some() {
            return Vec::new();
        }
        let Ok(hello) = Hello::decode(payload) else {
            return Vec::new();
        };
        let capabilities = if hello.capabilities == 0 {
            1
        } else {
            hello.capabilities
        };
        self.capabilities = Some(capabilities);
        self.record(|r| r.hellos.push((hello.client_name.clone(), capabilities)));
        self.authorised = self.certificate.as_ref().is_some_and(|certificate| {
            self.shared
                .state()
                .identities
                .values()
                .any(|known| known == certificate)
        });
        let level = AccessLevel {
            level: if self.authorised {
                LEVEL_FULL
            } else {
                LEVEL_NONE
            },
            device_name: self.shared.config.name.clone(),
            capabilities: self.shared.config.services,
        };
        let mut writes = self.auth(AuthCommand::AccessLevel, level.encode_to_vec());
        if self.shared.config.volume_report && self.authorised {
            writes.extend(self.message(SERVICE_VOLUME, vec![0x08, 0x01, 0x10, 0x19]));
        }
        writes
    }

    fn auth(&self, command: AuthCommand, body: Vec<u8>) -> Vec<Vec<u8>> {
        let message = AuthMessage {
            command: command as i32,
            body,
        };
        self.message(SERVICE_AUTH, message.encode_to_vec())
    }

    fn pairing_result(
        &self,
        status: PairingStatus,
        message: &str,
        identity: Option<IssuedIdentity>,
    ) -> Vec<Vec<u8>> {
        let (private_key, certificate) = identity
            .map(|identity| (identity.private_key, identity.certificate))
            .unwrap_or_default();
        let result = PairingResult {
            result: status as i32,
            message: message.to_owned(),
            private_key,
            certificate,
        };
        self.auth(AuthCommand::PairingResult, result.encode_to_vec())
    }

    fn on_auth(&mut self, payload: &[u8]) -> Vec<Vec<u8>> {
        let Ok(message) = AuthMessage::decode(payload) else {
            return Vec::new();
        };
        match AuthCommand::try_from(message.command) {
            Ok(AuthCommand::CodeRequest) => {
                let replaced = {
                    let mut state = self.shared.state();
                    state.codes_shown += 1;
                    let code = format!("{:06}", (state.codes_shown * 7919 + 1234) % 1_000_000);
                    let before = state.code.replace(Code {
                        code,
                        connection: self.id,
                        expires: Instant::now() + self.shared.config.code_lifetime,
                    });
                    before.filter(|before| before.connection != self.id)
                };
                if let Some(before) = replaced {
                    let _ = self.shared.pushes.send(Push::PairingEnded {
                        connection: before.connection,
                        status: PairingStatus::Replaced,
                        message: "Replaced",
                    });
                }
                self.auth(AuthCommand::CodeShown, Vec::new())
            }
            Ok(AuthCommand::Code) => {
                let Ok(code) = PairingCode::decode(message.body.as_slice()) else {
                    return Vec::new();
                };
                let (matches, fail) = {
                    let mut state = self.shared.state();
                    let mine = state.code.take_if(|shown| shown.connection == self.id);
                    let matches = mine.is_some_and(|shown| shown.code == code.code);
                    let fail = matches && std::mem::take(&mut state.fail_next_identity);
                    (matches, fail)
                };
                if !matches {
                    return self.pairing_result(PairingStatus::WrongCode, "Wrong PIN", None);
                }
                if fail {
                    return self.pairing_result(
                        PairingStatus::IdentityFailed,
                        "Key generation failed",
                        None,
                    );
                }
                let identity = issue_identity();
                self.shared
                    .state()
                    .identities
                    .insert(code.client_id, identity.certificate.clone());
                self.authorised = true;
                self.record(|r| r.pairings += 1);
                self.pairing_result(PairingStatus::Paired, "Success", Some(identity))
            }
            Ok(AuthCommand::Unpair) => {
                match &self.certificate {
                    Some(certificate) => {
                        self.shared
                            .state()
                            .identities
                            .retain(|_, known| known != certificate);
                        self.record(|r| r.unpairs += 1);
                    }
                    None => self.record(|r| r.unpairs_without_certificate += 1),
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn on_host_info(&self, payload: &[u8]) -> Vec<Vec<u8>> {
        let Ok(message) = HostInfoMessage::decode(payload) else {
            return Vec::new();
        };
        if message.command != HostInfoCommand::Request as i32 {
            return Vec::new();
        }
        let config = &self.shared.config;
        let info = HostInfo {
            device_name: config.name.clone(),
            address: config.address.clone(),
            port: SHIELD_PORT,
            device_id: config.device_id.clone(),
            abis: config.abis.clone(),
        };
        let answer = HostInfoMessage {
            command: HostInfoCommand::HostInfo as i32,
            body: info.encode_to_vec(),
        };
        self.message(SERVICE_HOST_INFO, answer.encode_to_vec())
    }

    fn apps_message(&self, command: AppsCommand, body: Vec<u8>) -> Vec<Vec<u8>> {
        let message = AppsMessage {
            command: command as i32,
            body,
        };
        self.message(SERVICE_APPS, message.encode_to_vec())
    }

    fn on_apps(&self, payload: &[u8]) -> Vec<Vec<u8>> {
        let Ok(message) = AppsMessage::decode(payload) else {
            return Vec::new();
        };
        match AppsCommand::try_from(message.command) {
            Ok(AppsCommand::ListRequest) => {
                let apps = self.shared.state().apps.clone();
                if apps.is_empty() {
                    return Vec::new();
                }
                let list = AppList {
                    apps: with_banners(&self.shared, apps),
                };
                self.apps_message(AppsCommand::List, list.encode_to_vec())
            }
            Ok(AppsCommand::Launch) => {
                let Ok(launch) = Launch::decode(message.body.as_slice()) else {
                    return Vec::new();
                };
                self.record(|r| r.launches.push(launch.package.clone()));
                let answer = {
                    let state = self.shared.state();
                    if state.launches_unanswered {
                        LaunchAnswer::NoAnswer
                    } else if let Some(answer) = state.launch_answers.get(&launch.package) {
                        *answer
                    } else if state.apps.iter().any(|app| app.package == launch.package) {
                        LaunchAnswer::Started
                    } else {
                        LaunchAnswer::NoSuchApp
                    }
                };
                let result = match answer {
                    LaunchAnswer::Started => 0,
                    LaunchAnswer::NoSuchApp => 1,
                    LaunchAnswer::NoAnswer => return Vec::new(),
                };
                let result = LaunchResult { result };
                self.apps_message(AppsCommand::LaunchResult, result.encode_to_vec())
            }
            _ => Vec::new(),
        }
    }

    fn on_push(&mut self, push: Push) -> Vec<Vec<u8>> {
        match push {
            Push::PairingEnded {
                connection,
                status,
                message,
            } if connection == self.id && self.capabilities() & CODE_EXPIRY != 0 => {
                self.pairing_result(status, message, None)
            }
            Push::App { command, app } if self.authorised && self.capabilities() & APPS != 0 => {
                let app = if command == AppsCommand::AppRemoved {
                    app
                } else {
                    with_banners(&self.shared, vec![app]).remove(0)
                };
                self.apps_message(command, app.encode_to_vec())
            }
            _ => Vec::new(),
        }
    }

    fn on_expiry(&mut self) -> Vec<Vec<u8>> {
        let expired = self
            .shared
            .state()
            .code
            .take_if(|code| code.connection == self.id && code.expires <= Instant::now())
            .is_some();
        if expired && self.capabilities() & CODE_EXPIRY != 0 {
            self.pairing_result(PairingStatus::Expired, "Time out", None)
        } else {
            Vec::new()
        }
    }
}

/// With [`ShieldConfig::banners`], the apps with the addresses of their banners on a banner server
/// started for them, as the SHIELD starts one for each list and report; an app with
/// [`Banner::OtherHost`] gets an address at [`OTHER_HOST`]. Otherwise the apps as they are.
fn with_banners(shared: &Arc<Shared>, apps: Vec<App>) -> Vec<App> {
    if !shared.config.banners {
        return apps;
    }
    let answer: banners::Answer = {
        let shared = Arc::clone(shared);
        Arc::new(move |path: &str| {
            shared
                .record
                .send_modify(|r| r.banner_requests.push(path.to_owned()));
            let banner = shared.state().banners.get(path).copied();
            banner.unwrap_or_default().body()
        })
    };
    let port = banners::start(BANNER_IDLE, answer);
    shared.record.send_modify(|r| r.banner_ports.push(port));
    let state = shared.state();
    apps.into_iter()
        .map(|mut app| {
            let banner = state.banners.get(&app.package).copied();
            let host = if banner == Some(Banner::OtherHost) {
                OTHER_HOST
            } else {
                "127.0.0.1"
            };
            app.banner_url = format!("http://{host}:{port}/{}", app.package);
            app
        })
        .collect()
}

/// Sleeps until the deadline, or forever without one.
async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}
