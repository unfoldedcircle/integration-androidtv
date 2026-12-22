//! The one seam between the device task and the network (design D1 of the change
//! device-connection): connecting to the remote service of a TV, reading the identifier in the
//! certificate of the device at an address, searching the network for Android TVs, the
//! connector of Google Cast (design D1 of the change cast-media-info), the connector of the
//! app service of an NVIDIA SHIELD (design D2 of the change shield-apps), and the connector of
//! ADB (design D2 of the change adb-features).
//!
//! The task uses only the [`Network`] trait, so its tests run against a scripted network in
//! memory with paused time. [`TvNetwork`] is the production implementation on the protocol crate
//! and the SDK's discovery. Nothing here retries, waits for a next attempt or decides anything:
//! each call is one piece of I/O with its own time limit, and its result goes back to the task.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use androidtv_remote::keycode::{Direction, KeyCode};
use androidtv_remote::session::{Event, Features, Options, Requests, Session, State, VoiceStart};
use androidtv_remote::{
    DeviceCertificate, Error, Identity, MDNS_SERVICE_TYPE, PAIRING_PORT, REMOTE_PORT, tls,
};
use google_cast::api::{CastConnector, TlsConnector};
use tokio::sync::{broadcast, watch};
use tracing::debug;
use ucr_integration::discovery::{Discovery, MdnsQuery};

use super::machine::TvInfo;
use crate::setup::client_name;

/// How long the certificate at an address may take to be read: TCP and the TLS handshake on the
/// pairing port.
pub const IDENTIFY_LIMIT: Duration = Duration::from_secs(10);

/// How long a search listens for the announcements of the TVs (`device-discovery`).
pub const SEARCH_TIME: Duration = Duration::from_secs(10);

/// A ready connection to the remote service of a TV.
pub struct Connection<R, S> {
    /// What the TV told about itself, and the identifier in the certificate it presented.
    pub info: TvInfo,
    /// Sends key presses and app links on this connection. Clones do not keep it open.
    pub requests: R,
    /// What the TV reports: power, foreground app, volume. What it reported while the
    /// connection started is the current value, not a change.
    pub state: watch::Receiver<State>,
    /// What the TV does that is not state, from the moment the connection was ready: the voice
    /// events (design D5 of the change voice-assistant) and its errors.
    pub events: broadcast::Receiver<Event>,
    /// The session: tells when the connection has ended and why. Dropping it closes the
    /// connection.
    pub session: S,
}

impl<R, S> std::fmt::Debug for Connection<R, S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connection")
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

/// Requests on a ready connection: what a command of an entity sends.
pub trait TvRequests: Clone + Send + Sync + 'static {
    /// Sends a key press.
    fn key(
        &self,
        key: KeyCode,
        direction: Direction,
    ) -> impl Future<Output = Result<(), Error>> + Send;

    /// Asks the TV to open an app by a link or a package name.
    fn launch_app(&self, app: String) -> impl Future<Output = Result<(), Error>> + Send;

    /// Starts a voice session as `start` says and returns the TV's identifier of it (design D4
    /// of the change voice-assistant).
    fn start_voice(&self, start: VoiceStart) -> impl Future<Output = Result<i32, Error>> + Send;

    /// Sends audio of the open voice session: 16-bit mono samples at its rate.
    fn send_voice(
        &self,
        session: i32,
        audio: Vec<u8>,
    ) -> impl Future<Output = Result<(), Error>> + Send;

    /// Ends the open voice session with "voice end"; an end of a session that has ended does
    /// nothing.
    fn end_voice(&self, session: i32) -> impl Future<Output = Result<(), Error>> + Send;
}

/// A ready session, as the task holds it.
pub trait TvSession: Send + Sync + 'static {
    /// Waits until the connection has ended and returns why. Cancel-safe: a wait that is
    /// dropped loses nothing, and every call returns the same reason.
    fn closed(&self) -> impl Future<Output = Error> + Send;
}

/// The connector of the app service of an NVIDIA SHIELD (design D2 of the change shield-apps).
/// The task clones it into each attempt, so that the attempt owns what it needs.
pub trait ShieldConnector: Clone + Send + Sync + 'static {
    /// Connects to the SHIELD's service at `address` with the `identity` the SHIELD issued, and
    /// returns once the greeting was answered, within the crate's connect limit.
    fn connect(
        &self,
        address: String,
        identity: Arc<shield_remote::Identity>,
    ) -> impl Future<Output = Result<shield_remote::Client, shield_remote::Error>> + Send + 'static;
}

/// The SHIELD's service on its port, greeted with the client name of the Remote.
#[derive(Debug, Clone)]
pub struct ShieldTcp {
    port: u16,
    client_name: String,
}

impl Default for ShieldTcp {
    /// The port of a real SHIELD ([`shield_remote::PORT`]) and the client name
    /// [`client_name::FALLBACK`].
    fn default() -> Self {
        Self {
            port: shield_remote::PORT,
            client_name: client_name::FALLBACK.to_owned(),
        }
    }
}

impl ShieldConnector for ShieldTcp {
    fn connect(
        &self,
        address: String,
        identity: Arc<shield_remote::Identity>,
    ) -> impl Future<Output = Result<shield_remote::Client, shield_remote::Error>> + Send + 'static
    {
        let port = self.port;
        let options = shield_remote::Options::new(self.client_name.clone())
            .with_identity((*identity).clone());
        async move { shield_remote::Client::connect(&address, port, options).await }
    }
}

/// A connector that reaches no SHIELD: every attempt fails at once as "connection failed". For
/// the networks of tests that have no SHIELD.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoShield;

impl ShieldConnector for NoShield {
    fn connect(
        &self,
        _: String,
        _: Arc<shield_remote::Identity>,
    ) -> impl Future<Output = Result<shield_remote::Client, shield_remote::Error>> + Send + 'static
    {
        std::future::ready(Err(shield_remote::Error::ConnectionClosed))
    }
}

/// The connector of a TV's ADB service (design D2 of the change adb-features). The task clones it
/// into each attempt, so that the attempt owns what it needs.
///
/// It has no way to offer the key to the TV: a TV that does not know the key answers with an
/// error, and no dialog appears on it. Only the setup offers a key, on a connection of its own.
pub trait AdbConnector: Clone + Send + Sync + 'static {
    /// Connects to the TV's ADB service at `address` and `port`, proves the `key`, and returns
    /// once the TV opened the connection.
    fn connect(
        &self,
        address: String,
        port: u16,
        key: Arc<adb_client::Key>,
    ) -> impl Future<Output = Result<adb_client::Client, adb_client::Error>> + Send + 'static;
}

/// ADB over TCP with the crate `adb-client`.
#[derive(Debug, Clone, Copy, Default)]
pub struct AdbTcp;

impl AdbConnector for AdbTcp {
    fn connect(
        &self,
        address: String,
        port: u16,
        key: Arc<adb_client::Key>,
    ) -> impl Future<Output = Result<adb_client::Client, adb_client::Error>> + Send + 'static {
        // Without `offer_key`: a key the TV does not know ends the attempt.
        let options = adb_client::Options::new(key);
        async move { adb_client::Client::connect(&address, port, options).await }
    }
}

/// A connector that reaches no ADB service: every attempt fails at once as "connection failed".
/// For the networks of tests that have no ADB.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoAdb;

impl AdbConnector for NoAdb {
    fn connect(
        &self,
        _: String,
        _: u16,
        _: Arc<adb_client::Key>,
    ) -> impl Future<Output = Result<adb_client::Client, adb_client::Error>> + Send + 'static {
        std::future::ready(Err(adb_client::Error::ConnectionClosed))
    }
}

/// All I/O of the device task towards TVs. Each call returns a future that owns what it needs,
/// so that the task can keep it in a slot and drop it to abort it.
pub trait Network: Send + Sync + 'static {
    /// The requests of a connection.
    type Requests: TvRequests;
    /// The session of a connection.
    type Session: TvSession;
    /// The connector of Google Cast (design D1 of the change cast-media-info). The task clones it
    /// into each attempt, so that the attempt owns what it needs.
    type Cast: CastConnector + Clone;
    /// The connector of the SHIELD's app service (design D2 of the change shield-apps).
    type Shield: ShieldConnector;
    /// The connector of ADB (design D2 of the change adb-features).
    type Adb: AdbConnector;

    /// Connects to the remote service at `address` with the `identity` and returns once the
    /// TV is ready for commands.
    fn connect(
        &self,
        address: String,
        identity: Arc<Identity>,
        options: Options,
    ) -> impl Future<Output = Result<Connection<Self::Requests, Self::Session>, Error>> + Send + 'static;

    /// Reads the identifier in the certificate of the device at `address` on the pairing port,
    /// within [`IDENTIFY_LIMIT`], and closes the connection again. No pairing is started.
    fn identify(
        &self,
        address: String,
        identity: Arc<Identity>,
    ) -> impl Future<Output = Result<String, Error>> + Send + 'static;

    /// Searches the network for Android TVs and returns one address per TV found. A search that
    /// fails is logged and finds nothing (`device-discovery` "A failing search is an empty
    /// result").
    fn search(&self) -> impl Future<Output = Vec<String>> + Send + 'static;

    /// The connector of Google Cast.
    fn cast(&self) -> &Self::Cast;

    /// The connector of the SHIELD's app service.
    fn shield(&self) -> &Self::Shield;

    /// The connector of ADB.
    fn adb(&self) -> &Self::Adb;
}

impl TvRequests for Requests {
    fn key(
        &self,
        key: KeyCode,
        direction: Direction,
    ) -> impl Future<Output = Result<(), Error>> + Send {
        Requests::key(self, key, direction)
    }

    fn launch_app(&self, app: String) -> impl Future<Output = Result<(), Error>> + Send {
        let requests = self.clone();
        async move { requests.launch_app(&app).await }
    }

    fn start_voice(&self, start: VoiceStart) -> impl Future<Output = Result<i32, Error>> + Send {
        Requests::start_voice_with(self, start)
    }

    fn send_voice(
        &self,
        session: i32,
        audio: Vec<u8>,
    ) -> impl Future<Output = Result<(), Error>> + Send {
        Requests::send_voice(self, session, audio.into())
    }

    fn end_voice(&self, session: i32) -> impl Future<Output = Result<(), Error>> + Send {
        Requests::end_voice(self, session)
    }
}

impl TvSession for Session {
    fn closed(&self) -> impl Future<Output = Error> + Send {
        Session::closed(self)
    }
}

/// The network of the driver: the protocol crate towards the TVs, the SDK's discovery, the
/// Google Cast client, the SHIELD's protocol crate, and the ADB client.
#[derive(Debug, Clone)]
pub struct TvNetwork {
    discovery: Discovery,
    remote_port: u16,
    pairing_port: u16,
    cast: TlsConnector,
    shield: ShieldTcp,
}

impl TvNetwork {
    /// The network with the SDK's discovery and the ports of a real TV:
    /// [`REMOTE_PORT`], [`PAIRING_PORT`], [`google_cast::PORT`] for Google Cast, which it
    /// reaches with the protocol crate's TLS configuration without a client certificate (ADR
    /// 0006, design D5 of the change cast-client), and [`shield_remote::PORT`] for the SHIELD's
    /// app service, greeted with the client name [`client_name::FALLBACK`].
    ///
    /// # Panics
    ///
    /// Never: the TLS configuration fails only for a crypto provider without TLS versions, and
    /// the driver's provider `aws-lc-rs` has both.
    #[must_use]
    pub fn new(discovery: Discovery) -> Self {
        let tls = tls::config_without_identity().expect("aws-lc-rs offers TLS 1.2 and 1.3");
        Self {
            discovery,
            remote_port: REMOTE_PORT,
            pairing_port: PAIRING_PORT,
            cast: TlsConnector::new(Arc::new(tls)),
            shield: ShieldTcp::default(),
        }
    }

    /// The same network with other ports, for a simulated TV.
    #[must_use]
    pub fn with_ports(mut self, remote_port: u16, pairing_port: u16) -> Self {
        self.remote_port = remote_port;
        self.pairing_port = pairing_port;
        self
    }

    /// The same network with another port of Google Cast, for a simulated TV.
    #[must_use]
    pub fn with_cast_port(mut self, port: u16) -> Self {
        self.cast.port = port;
        self
    }

    /// The same network with another port of the SHIELD's app service, for a simulated SHIELD.
    #[must_use]
    pub fn with_shield_port(mut self, port: u16) -> Self {
        self.shield.port = port;
        self
    }

    /// The same network greeting a SHIELD with this client name: the system's, as for a pairing.
    #[must_use]
    pub fn with_client_name(mut self, name: impl Into<String>) -> Self {
        self.shield.client_name = name.into();
        self
    }
}

impl Network for TvNetwork {
    type Requests = Requests;
    type Session = Session;
    type Cast = TlsConnector;
    type Shield = ShieldTcp;
    type Adb = AdbTcp;

    fn cast(&self) -> &TlsConnector {
        &self.cast
    }

    fn shield(&self) -> &ShieldTcp {
        &self.shield
    }

    fn adb(&self) -> &AdbTcp {
        &AdbTcp
    }

    fn connect(
        &self,
        address: String,
        identity: Arc<Identity>,
        options: Options,
    ) -> impl Future<Output = Result<Connection<Requests, Session>, Error>> + Send + 'static {
        let port = self.remote_port;
        async move {
            let session = Session::connect(&address, port, &identity, options).await?;
            let negotiated = session.info();
            let device = &negotiated.device;
            // The identifier is only compared with the stored one; a certificate that cannot
            // be read leaves it unknown.
            let identifier = DeviceCertificate::parse(&negotiated.tls.certificate)
                .ok()
                .map(|certificate| certificate.device_id());
            let info = TvInfo {
                manufacturer: device.manufacturer.clone(),
                model: device.model.clone(),
                identifier,
                voice: negotiated.active.contains(Features::VOICE),
                push_to_talk: negotiated.active.contains(Features::PTT_ASSISTANT),
                offers_push_to_talk: negotiated.supported.contains(Features::PTT_ASSISTANT),
                // The TV reports what it supports whatever was asked for (design D1 of the
                // change voice-by-support).
                offers_voice: negotiated.supported.contains(Features::VOICE),
                remote_service_version: device.software_version.clone(),
                os_version: device.os_version.clone(),
            };
            let requests = session.requests();
            let state = session.state();
            let events = session.events();
            Ok(Connection {
                info,
                requests,
                state,
                events,
                session,
            })
        }
    }

    fn identify(
        &self,
        address: String,
        identity: Arc<Identity>,
    ) -> impl Future<Output = Result<String, Error>> + Send + 'static {
        let port = self.pairing_port;
        async move {
            // The handshake alone presents the certificate; the connection is dropped after it,
            // before any message of a pairing.
            let connection = tls::connect(&address, port, &identity, IDENTIFY_LIMIT).await?;
            let certificate = DeviceCertificate::parse(&connection.info.certificate)?;
            Ok(certificate.device_id())
        }
    }

    fn search(&self) -> impl Future<Output = Vec<String>> + Send + 'static {
        let discovery = self.discovery.clone();
        async move {
            let query = MdnsQuery::new(MDNS_SERVICE_TYPE);
            let services = match discovery.find(query, SEARCH_TIME).await {
                Ok(services) => services,
                Err(error) => {
                    debug!(%error, "the search for Android TVs failed: nothing found");
                    return Vec::new();
                }
            };
            let mut addresses: Vec<String> = Vec::new();
            for service in services {
                // One address per TV, IPv4 preferred; a TV announced without one is skipped.
                if let Some(address) = service.ip_address().map(|ip| ip.to_string())
                    && !addresses.contains(&address)
                {
                    addresses.push(address);
                }
            }
            addresses
        }
    }
}
