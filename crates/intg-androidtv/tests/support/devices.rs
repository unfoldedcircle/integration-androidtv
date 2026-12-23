//! Helpers of the tests of the device task and the registry: a network scripted in memory with a
//! fake Google Cast, test entities through the hooks (design D15 of the change device-connection),
//! and a driver with the SDK's test client `TestRemote`.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use androidtv_remote::keycode::{Direction, KeyCode};
use androidtv_remote::session::{Event, Options, State, VoiceEvent, VoiceStart, VoiceTrigger};
use androidtv_remote::{Error, Identity};
use google_cast::api::{CastConnector, CastSession, CastState};
use intg_androidtv::adb::sources::Lists;
use intg_androidtv::device::commands::{Command, DeviceCommands};
use intg_androidtv::device::machine::{Report, TvInfo};
use intg_androidtv::device::network::{
    AdbConnector, AdbTcp, Connection, Network, ShieldConnector, TvNetwork, TvRequests, TvSession,
};
use intg_androidtv::device::view::{DeviceHooks, TvView};
use intg_androidtv::installed::list::InstalledApps;
use intg_androidtv::metadata;
use intg_androidtv::store::{ShieldPairing, StoredIdentity, Tv};
use serde_json::{Value, json};
use tokio::sync::{broadcast, oneshot, watch};
use tokio::time::Instant;
use ucr_integration::artwork::ArtworkConfig;
use ucr_integration::entity::{
    Button, ButtonCommand, CommandError, CommandHandler, EntityHandle, NoCommands, Sensor,
    SensorState, SensorUpdate,
};
use ucr_integration::{DeviceHandle, Integration, IntegrationHandle};
use ucr_integration_testing::TestRemote;

/// How long a test waits for something that happens at once.
pub const SOON: Duration = Duration::from_secs(5);

/// How long nothing has to arrive before a test takes it that nothing more comes.
pub const SILENCE: Duration = Duration::from_millis(150);

/// An identity that loads, generated once per test program: generating one takes a while.
pub fn identity() -> StoredIdentity {
    static PEM: OnceLock<(String, String)> = OnceLock::new();
    let (certificate, key) = PEM.get_or_init(|| {
        let generated = Identity::generate("test-remote").expect("an identity");
        (generated.certificate_pem, generated.key_pem)
    });
    StoredIdentity::new(certificate.clone(), key.clone())
}

/// A second identity, as after a new pairing.
pub fn other_identity() -> StoredIdentity {
    static PEM: OnceLock<(String, String)> = OnceLock::new();
    let (certificate, key) = PEM.get_or_init(|| {
        let generated = Identity::generate("test-remote-2").expect("an identity");
        (generated.certificate_pem, generated.key_pem)
    });
    StoredIdentity::new(certificate.clone(), key.clone())
}

/// A paired TV at an address.
pub fn tv(id: &str, address: &str) -> Tv {
    let mut tv = Tv::new(id);
    tv.set_address(address);
    tv.set_identity(Some(identity()));
    tv
}

/// A SHIELD pairing with an identity the simulated SHIELD issued under `client_id`, and the
/// fingerprint of its certificate.
pub fn shield_pairing(shield: &fake_tv::shield::SimulatedShield, client_id: &str) -> ShieldPairing {
    let issued = shield.issue_for(client_id);
    let identity = shield_remote::Identity::from_der(issued.private_key, issued.certificate)
        .expect("an identity");
    ShieldPairing::new(
        client_id,
        identity.certificate_pem(),
        identity.private_key_pem(),
        shield_remote::Fingerprint::of(shield.certificate()),
    )
}

/// The SHIELD's app service of the scripted network: an attempt to any address reaches the
/// simulated SHIELD on the loopback address at the port the test set; without one, it fails at
/// once.
#[derive(Clone, Default)]
pub struct ScriptedShield {
    port: Arc<Mutex<Option<u16>>>,
    attempts: Arc<Mutex<Vec<String>>>,
}

impl ScriptedShield {
    /// The addresses of the attempts so far.
    pub fn attempts(&self) -> Vec<String> {
        self.attempts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl ShieldConnector for ScriptedShield {
    fn connect(
        &self,
        address: String,
        identity: Arc<shield_remote::Identity>,
    ) -> impl Future<Output = Result<shield_remote::Client, shield_remote::Error>> + Send + 'static
    {
        let port = *self.port.lock().unwrap_or_else(PoisonError::into_inner);
        self.attempts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(address);
        async move {
            let Some(port) = port else {
                return Err(shield_remote::Error::ConnectionClosed);
            };
            let options = shield_remote::Options::new("test").with_identity((*identity).clone());
            shield_remote::Client::connect("127.0.0.1", port, options).await
        }
    }
}

/// What the ADB port of the TVs of the scripted network does with an attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AdbAnswer {
    /// Nobody listens: the attempt fails at once.
    #[default]
    Refuse,
    /// Takes the attempt and never answers.
    Hang,
    /// Is the simulated ADB device at this port of the loopback address.
    Device(u16),
}

/// An attempt to reach the ADB service of a scripted TV.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbTry {
    pub at: Instant,
    pub address: String,
    pub port: u16,
    /// How it ended: `None` while it runs, or when the driver dropped it.
    pub result: Option<Result<(), adb_client::ErrorKind>>,
}

/// The ADB service of the TVs of the scripted network. It connects as the driver does, without
/// offering the key.
#[derive(Clone, Default)]
pub struct ScriptedAdb {
    answer: Arc<Mutex<AdbAnswer>>,
    tries: Arc<watch::Sender<Vec<AdbTry>>>,
}

impl ScriptedAdb {
    pub fn answer(&self, answer: AdbAnswer) {
        *self.answer.lock().unwrap_or_else(PoisonError::into_inner) = answer;
    }

    /// The attempts so far.
    pub fn tries(&self) -> Vec<AdbTry> {
        self.tries.borrow().clone()
    }

    /// Waits until the attempts satisfy `condition`, at most `limit`: of paused time when the
    /// clock is paused.
    pub async fn wait_within(
        &self,
        limit: Duration,
        condition: impl FnMut(&Vec<AdbTry>) -> bool,
    ) -> Vec<AdbTry> {
        let mut tries = self.tries.subscribe();
        let reached = tokio::time::timeout(limit, tries.wait_for(condition)).await;
        let tries = reached.unwrap_or_else(|_| panic!("in time: {:?}", self.tries()));
        tries.expect("the attempts live").clone()
    }

    /// Waits until `count` attempts connected. The driver knows it then, too: it takes the client
    /// in the same step.
    pub async fn connected(&self, count: usize) -> Vec<AdbTry> {
        let connected = |tries: &Vec<AdbTry>| {
            let ok = tries.iter().filter(|one| one.result == Some(Ok(())));
            ok.count() >= count
        };
        self.wait_within(SOON, connected).await
    }

    /// Waits until the last attempt failed with `kind`.
    pub async fn failed(&self, kind: adb_client::ErrorKind) -> Vec<AdbTry> {
        let failed = |tries: &Vec<AdbTry>| {
            let last = tries.last().and_then(|one| one.result);
            last == Some(Err(kind))
        };
        self.wait_within(SOON, failed).await
    }
}

impl AdbConnector for ScriptedAdb {
    fn connect(
        &self,
        address: String,
        port: u16,
        key: Arc<adb_client::Key>,
    ) -> impl Future<Output = Result<adb_client::Client, adb_client::Error>> + Send + 'static {
        let answer = *self.answer.lock().unwrap_or_else(PoisonError::into_inner);
        let tries = self.tries.clone();
        async move {
            let mut number = 0;
            tries.send_modify(|tries| {
                number = tries.len();
                tries.push(AdbTry {
                    at: Instant::now(),
                    address,
                    port,
                    result: None,
                });
            });
            let result = match answer {
                AdbAnswer::Refuse => {
                    Err(adb_client::Error::Io(std::io::ErrorKind::ConnectionRefused))
                }
                AdbAnswer::Hang => std::future::pending().await,
                AdbAnswer::Device(port) => AdbTcp.connect("127.0.0.1".to_owned(), port, key).await,
            };
            let ended = result.as_ref().map(|_| ()).map_err(|error| error.kind());
            tries.send_modify(|tries| tries[number].result = Some(ended));
            result
        }
    }
}

/// What a TV at an address does with an attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Accepts it: the session is ready at once.
    Accept,
    /// Nobody answers: the attempt fails at once.
    Refuse,
    /// Rejects the identity.
    Reject,
    /// Takes the connection and never answers.
    Hang,
    /// Makes the attempt panic, and with it the task of the TV.
    Panic,
}

/// What happened in the scripted network.
#[derive(Debug, Clone, Default)]
pub struct Record {
    /// The attempts: when, and to which address.
    pub attempts: Vec<(Instant, String)>,
    /// Attempts that were dropped while they ran.
    pub dropped: usize,
    /// The addresses whose certificate was read.
    pub identified: Vec<String>,
    /// When the searches started.
    pub searches: Vec<Instant>,
    /// The keys sent, by their code.
    pub keys: Vec<i32>,
    /// Sessions open now.
    pub open: usize,
    /// What reached the sessions, in order, with when: `key <code> <direction>`,
    /// `app <link>`, `voice start key <code>` or `voice start ptt`, `voice audio <bytes>`,
    /// `voice end <session>`, and `closed` when the driver dropped a session.
    pub wire: Vec<(Instant, String)>,
    /// The options of the attempts, in order.
    pub options: Vec<Options>,
    /// The voice session open on the TV of the last session, if any.
    pub voice_open: Option<i32>,
}

impl Record {
    /// The lines of [`wire`](Self::wire), without the times.
    pub fn lines(&self) -> Vec<String> {
        self.wire.iter().map(|(_, line)| line.clone()).collect()
    }

    /// When the line was recorded first.
    pub fn at(&self, line: &str) -> Option<Instant> {
        self.wire.iter().find(|(_, l)| l == line).map(|(at, _)| *at)
    }
}

/// A session of the scripted network, for the test to report on and to end.
#[derive(Clone)]
pub struct ScriptedSession {
    state: Arc<watch::Sender<State>>,
    end: Arc<watch::Sender<Option<Error>>>,
    open: Arc<AtomicBool>,
    events: broadcast::Sender<Event>,
    voice: Arc<Mutex<VoiceSide>>,
    record: Arc<watch::Sender<Record>>,
}

/// The voice sessions of a scripted session: the open one and the last identifier given out.
#[derive(Debug, Default)]
struct VoiceSide {
    open: Option<i32>,
    last: i32,
}

impl ScriptedSession {
    /// The TV does something about voice. An end or a rejection ends the open session first.
    pub fn voice(&self, event: VoiceEvent) {
        if let VoiceEvent::EndedByTv { session } | VoiceEvent::Rejected { session } = event {
            let mut voice = self.voice.lock().unwrap_or_else(PoisonError::into_inner);
            if voice.open == Some(session) {
                voice.open = None;
                self.record.send_modify(|r| r.voice_open = None);
            }
        }
        let _ = self.events.send(Event::Voice(event));
    }

    /// The TV reports a state.
    pub fn report(&self, change: impl FnOnce(&mut State)) {
        self.state.send_modify(change);
    }

    /// The TV ends the session.
    pub fn end(&self) {
        self.end.send_if_modified(|end| {
            if end.is_some() {
                return false;
            }
            *end = Some(Error::Lost(Box::new(Error::ConnectionClosed)));
            true
        });
    }

    /// Whether the driver holds the session.
    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
struct Script {
    answers: HashMap<String, Answer>,
    certificates: HashMap<String, String>,
    found: Vec<String>,
    sessions: Vec<ScriptedSession>,
    push_to_talk: bool,
    voice: bool,
    versions: (String, String),
    /// `None`: `Acme` and `Scripted`.
    product: Option<(String, String)>,
}

/// Whether the TVs ask for a voice session after the key; they do at once while `true`.
#[derive(Clone)]
struct VoiceGate(Arc<watch::Sender<bool>>);

impl Default for VoiceGate {
    fn default() -> Self {
        Self(Arc::new(watch::channel(true).0))
    }
}

/// A network in memory: each address answers as the test says, the certificates carry the
/// identifiers the test gives them, and a search finds the addresses the test lists. Its Google
/// Cast is a [`FakeCast`].
#[derive(Clone, Default)]
pub struct ScriptedNetwork {
    script: Arc<Mutex<Script>>,
    record: Arc<watch::Sender<Record>>,
    cast: FakeCast,
    shield: ScriptedShield,
    adb: ScriptedAdb,
    gate: VoiceGate,
}

impl ScriptedNetwork {
    /// Its SHIELD connector.
    pub fn scripted_shield(&self) -> &ScriptedShield {
        &self.shield
    }

    /// The ADB service of every TV of the network.
    pub fn scripted_adb(&self) -> &ScriptedAdb {
        &self.adb
    }

    /// The SHIELD's app service is the simulated SHIELD at this port from now on.
    pub fn shield_at(&self, port: u16) {
        *self
            .shield
            .port
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(port);
    }

    /// Its Google Cast.
    pub fn google_cast(&self) -> &FakeCast {
        &self.cast
    }

    /// How the TV at `address` answers from now on; nobody answers at an address not set.
    pub fn answer(&self, address: &str, answer: Answer) {
        self.script().answers.insert(address.to_owned(), answer);
    }

    /// The identifier in the certificate at `address`; reading one at an address not set fails.
    pub fn certificate(&self, address: &str, identifier: &str) {
        self.script()
            .certificates
            .insert(address.to_owned(), identifier.to_owned());
    }

    /// Whether the TVs offer push-to-talk from now on; they do not by default. A session grants
    /// voice and push-to-talk when it is asked for them.
    pub fn offer_push_to_talk(&self, offers: bool) {
        self.script().push_to_talk = offers;
    }

    /// Whether the TVs offer voice from now on; they do not by default. A session grants voice
    /// only when the TV offers it and it is asked for, as the protocol crate does.
    pub fn offer_voice(&self, offers: bool) {
        self.script().voice = offers;
    }

    /// The versions the TVs report from now on: of the remote service and of Android. Empty by
    /// default.
    pub fn report_versions(&self, remote_service: &str, os: &str) {
        self.script().versions = (remote_service.to_owned(), os.to_owned());
    }

    /// The manufacturer and the model the TVs report from now on, `Acme` and `Scripted` by default.
    /// Empty for a TV that reports none.
    pub fn report_product(&self, manufacturer: &str, model: &str) {
        self.script().product = Some((manufacturer.to_owned(), model.to_owned()));
    }

    /// Whether the TVs ask for the voice session after the key: at once while `true` (the
    /// default); a start waits after its line while `false`, until it is `true` again.
    pub fn ask_for_voice(&self, asks: bool) {
        self.gate.0.send_replace(asks);
    }

    /// What a search finds from now on.
    pub fn find(&self, addresses: &[&str]) {
        self.script().found = addresses.iter().map(|a| (*a).to_owned()).collect();
    }

    /// The `n`-th session that was accepted, from 0.
    pub fn session(&self, n: usize) -> ScriptedSession {
        self.script().sessions[n].clone()
    }

    /// What happened so far.
    pub fn record(&self) -> Record {
        self.record.borrow().clone()
    }

    /// Waits until what happened satisfies `condition`, at most [`SOON`].
    pub async fn wait_for(&self, condition: impl FnMut(&Record) -> bool) -> Record {
        self.wait_within(SOON, condition).await
    }

    /// Waits until what happened satisfies `condition`, at most `limit`: of paused time when
    /// the clock is paused.
    pub async fn wait_within(
        &self,
        limit: Duration,
        condition: impl FnMut(&Record) -> bool,
    ) -> Record {
        let mut record = self.record.subscribe();
        let reached = tokio::time::timeout(limit, record.wait_for(condition)).await;
        let record = reached.unwrap_or_else(|_| panic!("in time: {:?}", self.record()));
        record.expect("the record lives").clone()
    }

    /// Waits until `count` attempts were made.
    pub async fn attempts(&self, count: usize) -> Vec<(Instant, String)> {
        self.wait_for(|r| r.attempts.len() >= count).await.attempts
    }

    fn script(&self) -> std::sync::MutexGuard<'_, Script> {
        self.script.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Counts an attempt as dropped unless it is defused.
struct Dropped(Option<Arc<watch::Sender<Record>>>);

impl Drop for Dropped {
    fn drop(&mut self) {
        if let Some(record) = self.0.take() {
            record.send_modify(|r| r.dropped += 1);
        }
    }
}

/// Counts a session as closed when the driver drops it.
struct Closes {
    open: Arc<AtomicBool>,
    record: Arc<watch::Sender<Record>>,
}

impl Drop for Closes {
    fn drop(&mut self) {
        self.open.store(false, Ordering::SeqCst);
        self.record.send_modify(|r| {
            r.open -= 1;
            // The TV's voice session ends with the connection.
            r.voice_open = None;
            r.wire.push((Instant::now(), "closed".to_owned()));
        });
    }
}

/// A scripted session as the driver holds it: ends when the test ends it, and counts as closed
/// once the driver drops it.
pub struct HeldSession {
    end: watch::Receiver<Option<Error>>,
    _closes: Closes,
}

impl TvSession for HeldSession {
    async fn closed(&self) -> Error {
        let mut end = self.end.clone();
        match end.wait_for(Option::is_some).await {
            Ok(reason) => reason
                .clone()
                .unwrap_or(Error::Lost(Box::new(Error::ConnectionClosed))),
            Err(_) => Error::Lost(Box::new(Error::ConnectionClosed)),
        }
    }
}

/// The requests of a scripted session.
#[derive(Clone)]
pub struct ScriptedRequests {
    open: Arc<AtomicBool>,
    record: Arc<watch::Sender<Record>>,
    granted: Options,
    voice: Arc<Mutex<VoiceSide>>,
    gate: VoiceGate,
}

impl ScriptedRequests {
    fn line(&self, line: String) -> Result<(), Error> {
        if !self.open.load(Ordering::SeqCst) {
            return Err(Error::Lost(Box::new(Error::ConnectionClosed)));
        }
        self.record
            .send_modify(|r| r.wire.push((Instant::now(), line)));
        Ok(())
    }

    fn voice(&self) -> std::sync::MutexGuard<'_, VoiceSide> {
        self.voice.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_open(&self, open: Option<i32>) {
        self.voice().open = open;
        self.record.send_modify(|r| r.voice_open = open);
    }
}

impl TvRequests for ScriptedRequests {
    async fn key(&self, key: KeyCode, direction: Direction) -> Result<(), Error> {
        if !self.open.load(Ordering::SeqCst) {
            return Err(Error::Lost(Box::new(Error::ConnectionClosed)));
        }
        self.record.send_modify(|r| {
            r.keys.push(key.value());
            let line = format!("key {} {}", key.value(), direction.as_str_name());
            r.wire.push((Instant::now(), line));
        });
        Ok(())
    }

    async fn launch_app(&self, app: String) -> Result<(), Error> {
        self.line(format!("app {app}"))
    }

    /// A key starts a session with the next positive identifier, push-to-talk with the next
    /// negative one, at once.
    async fn start_voice(&self, start: VoiceStart) -> Result<i32, Error> {
        if !self.granted.voice {
            return Err(Error::VoiceNotGranted);
        }
        let line = match start.trigger {
            VoiceTrigger::Key(key) => format!("voice start key {}", key.value()),
            VoiceTrigger::PushToTalk if !self.granted.ptt => {
                return Err(Error::PushToTalkNotGranted);
            }
            VoiceTrigger::PushToTalk => "voice start ptt".to_owned(),
        };
        if self.voice().open.is_some() {
            return Err(Error::VoiceBusy);
        }
        self.line(line)?;
        if matches!(start.trigger, VoiceTrigger::Key(_)) {
            let mut gate = self.gate.0.subscribe();
            let _ = gate.wait_for(|asks| *asks).await;
        }
        let session = {
            let mut voice = self.voice();
            voice.last += 1;
            match start.trigger {
                VoiceTrigger::PushToTalk => -voice.last,
                VoiceTrigger::Key(_) => voice.last,
            }
        };
        self.set_open(Some(session));
        Ok(session)
    }

    async fn send_voice(&self, session: i32, audio: Vec<u8>) -> Result<(), Error> {
        if self.voice().open != Some(session) {
            return Err(Error::NoVoiceSession(session));
        }
        self.line(format!("voice audio {}", audio.len()))
    }

    async fn end_voice(&self, session: i32) -> Result<(), Error> {
        if self.voice().open != Some(session) {
            return Ok(());
        }
        self.line(format!("voice end {session}"))?;
        self.set_open(None);
        Ok(())
    }
}

impl Network for ScriptedNetwork {
    type Requests = ScriptedRequests;
    type Session = HeldSession;
    type Cast = FakeCast;
    type Shield = ScriptedShield;
    type Adb = ScriptedAdb;

    fn adb(&self) -> &ScriptedAdb {
        &self.adb
    }

    fn cast(&self) -> &FakeCast {
        &self.cast
    }

    fn shield(&self) -> &ScriptedShield {
        &self.shield
    }

    fn connect(
        &self,
        address: String,
        _: Arc<Identity>,
        options: Options,
    ) -> impl Future<Output = Result<Connection<ScriptedRequests, HeldSession>, Error>> + Send + 'static
    {
        let script = self.script.clone();
        let record = self.record.clone();
        let gate = self.gate.clone();
        async move {
            record.send_modify(|r| {
                r.attempts.push((Instant::now(), address.clone()));
                r.options.push(options);
            });
            let mut dropped = Dropped(Some(record.clone()));
            let (answer, identifier, offers_push_to_talk, offers_voice, versions, product) = {
                let script = script.lock().unwrap_or_else(PoisonError::into_inner);
                let answer = script.answers.get(&address).copied();
                let identifier = script.certificates.get(&address).cloned();
                (
                    answer,
                    identifier,
                    script.push_to_talk,
                    script.voice,
                    script.versions.clone(),
                    script.product.clone(),
                )
            };
            let result = match answer.unwrap_or(Answer::Refuse) {
                Answer::Refuse => Err(Error::Io(std::sync::Arc::new(
                    std::io::ErrorKind::ConnectionRefused.into(),
                ))),
                Answer::Reject => Err(Error::Unauthorized(
                    rustls::AlertDescription::CertificateUnknown,
                )),
                Answer::Hang => std::future::pending().await,
                Answer::Panic => {
                    dropped.0 = None;
                    panic!("the scripted attempt to {address} panics");
                }
                Answer::Accept => {
                    let (state, state_rx) = watch::channel(State {
                        is_on: true,
                        ..State::default()
                    });
                    let (end, ended) = watch::channel(None);
                    let open = Arc::new(AtomicBool::new(true));
                    let (events, events_rx) = broadcast::channel(16);
                    let voice = Arc::new(Mutex::new(VoiceSide::default()));
                    let session = ScriptedSession {
                        state: Arc::new(state),
                        end: Arc::new(end),
                        open: open.clone(),
                        events,
                        voice: voice.clone(),
                        record: record.clone(),
                    };
                    let granted = Options {
                        voice: options.voice && offers_voice,
                        ptt: options.voice && offers_voice && options.ptt && offers_push_to_talk,
                        ..options
                    };
                    script
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .sessions
                        .push(session);
                    record.send_modify(|r| r.open += 1);
                    let closes = Closes {
                        open: open.clone(),
                        record: record.clone(),
                    };
                    let (manufacturer, model) =
                        product.unwrap_or_else(|| ("Acme".to_owned(), "Scripted".to_owned()));
                    Ok(Connection {
                        info: TvInfo {
                            manufacturer,
                            model,
                            identifier,
                            voice: granted.voice,
                            push_to_talk: granted.ptt,
                            offers_push_to_talk,
                            offers_voice,
                            remote_service_version: versions.0,
                            os_version: versions.1,
                        },
                        requests: ScriptedRequests {
                            open,
                            record: record.clone(),
                            granted,
                            voice,
                            gate,
                        },
                        state: state_rx,
                        events: events_rx,
                        session: HeldSession {
                            end: ended,
                            _closes: closes,
                        },
                    })
                }
            };
            dropped.0 = None;
            result
        }
    }

    fn identify(
        &self,
        address: String,
        _: Arc<Identity>,
    ) -> impl Future<Output = Result<String, Error>> + Send + 'static {
        let identifier = self.script().certificates.get(&address).cloned();
        self.record
            .send_modify(|r| r.identified.push(address.clone()));
        std::future::ready(identifier.ok_or(Error::ConnectionClosed))
    }

    fn search(&self) -> impl Future<Output = Vec<String>> + Send + 'static {
        let found = self.script().found.clone();
        self.record.send_modify(|r| r.searches.push(Instant::now()));
        std::future::ready(found)
    }
}

/// What a [`FakeCast`] does with an attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CastAnswer {
    /// Connects: the session is ready at once, with the snapshot of [`FakeCast::start_with`].
    Accept,
    /// Nobody answers: the attempt fails at once.
    #[default]
    Refuse,
    /// Never answers.
    Hang,
}

/// What a fake Cast session does with a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CastReply {
    /// Takes it: a volume or mute is reported in the snapshot before the answer, as a receiver
    /// answers SET_VOLUME with its status.
    #[default]
    Answer,
    /// Refuses it with `INVALID_REQUEST`.
    Refuse,
    /// Never answers.
    Hang,
}

/// What happened at the fake Google Cast.
#[derive(Debug, Clone, Default)]
pub struct CastRecord {
    /// The attempts: when, and to which address.
    pub attempts: Vec<(Instant, IpAddr)>,
    /// The requests, in order, with when: `seek <s>`, `volume <level>`, `muted <bool>`.
    pub requests: Vec<(Instant, String)>,
    /// Sessions open now.
    pub open: usize,
    /// Sessions the driver let go of.
    pub closed: usize,
    /// Calls of `close()`.
    pub close_calls: usize,
    /// Attempts the driver dropped while they ran.
    pub abandoned: usize,
}

impl CastRecord {
    /// The requests without their times.
    pub fn lines(&self) -> Vec<String> {
        self.requests.iter().map(|(_, line)| line.clone()).collect()
    }
}

#[derive(Default)]
struct CastScript {
    answer: CastAnswer,
    reply: CastReply,
    start: CastState,
    close_hangs: bool,
    sessions: Vec<FakeCastSession>,
}

/// A Google Cast connector in memory: attempts answer as the test says, and each session's
/// snapshot, requests and end are the test's.
#[derive(Clone, Default)]
pub struct FakeCast {
    script: Arc<Mutex<CastScript>>,
    record: Arc<watch::Sender<CastRecord>>,
}

impl std::fmt::Debug for FakeCast {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeCast").finish_non_exhaustive()
    }
}

impl FakeCast {
    /// How the next attempts answer; they fail until this is set.
    pub fn answer(&self, answer: CastAnswer) {
        self.script().answer = answer;
    }

    /// How the requests of every session are answered from now on.
    pub fn reply(&self, reply: CastReply) {
        self.script().reply = reply;
    }

    /// The snapshot a new session starts with.
    pub fn start_with(&self, state: CastState) {
        self.script().start = state;
    }

    /// Whether `close()` of a session never returns, as a receiver that does not answer.
    pub fn close_hangs(&self, hangs: bool) {
        self.script().close_hangs = hangs;
    }

    /// The `n`-th session that was opened, from 0.
    pub fn session(&self, n: usize) -> FakeCastSession {
        self.script().sessions[n].clone()
    }

    /// What happened so far.
    pub fn record(&self) -> CastRecord {
        self.record.borrow().clone()
    }

    /// Waits until what happened satisfies `condition`, at most [`SOON`] (of paused time when the
    /// clock is paused).
    pub async fn wait_for(&self, condition: impl FnMut(&CastRecord) -> bool) -> CastRecord {
        let mut record = self.record.subscribe();
        let reached = tokio::time::timeout(SOON, record.wait_for(condition)).await;
        let record = reached.unwrap_or_else(|_| panic!("in time: {:?}", self.record()));
        record.expect("the record lives").clone()
    }

    fn script(&self) -> std::sync::MutexGuard<'_, CastScript> {
        self.script.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A fake Cast session, for the test to report on and to end.
#[derive(Clone)]
pub struct FakeCastSession {
    state: Arc<watch::Sender<CastState>>,
    end: Arc<watch::Sender<Option<google_cast::Error>>>,
}

impl FakeCastSession {
    /// The receiver reports a new snapshot.
    pub fn report(&self, change: impl FnOnce(&mut CastState)) {
        self.state.send_modify(change);
    }

    /// The connection is lost.
    pub fn end(&self) {
        self.end.send_if_modified(|end| {
            if end.is_some() {
                return false;
            }
            *end = Some(google_cast::Error::Lost(Box::new(
                google_cast::Error::ConnectionClosed,
            )));
            true
        });
    }
}

/// Counts a fake Cast attempt as abandoned when the driver drops it while it runs, unless it is
/// defused.
struct CastAbandoned(Option<Arc<watch::Sender<CastRecord>>>);

impl Drop for CastAbandoned {
    fn drop(&mut self) {
        if let Some(record) = self.0.take() {
            record.send_modify(|r| r.abandoned += 1);
        }
    }
}

/// Counts a fake Cast session as closed when the driver lets go of it.
struct CastCloses(Arc<watch::Sender<CastRecord>>);

impl Drop for CastCloses {
    fn drop(&mut self) {
        self.0.send_modify(|r| {
            r.open -= 1;
            r.closed += 1;
        });
    }
}

/// A fake Cast session as the driver holds it.
pub struct HeldCast {
    state: Arc<watch::Sender<CastState>>,
    end: watch::Receiver<Option<google_cast::Error>>,
    script: Arc<Mutex<CastScript>>,
    record: Arc<watch::Sender<CastRecord>>,
    _closes: CastCloses,
}

impl HeldCast {
    async fn request(
        &self,
        line: String,
        change: impl FnOnce(&mut CastState),
    ) -> Result<(), google_cast::Error> {
        self.record
            .send_modify(|r| r.requests.push((Instant::now(), line)));
        let reply = self
            .script
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .reply;
        match reply {
            CastReply::Answer => {
                self.state.send_modify(change);
                Ok(())
            }
            CastReply::Refuse => Err(google_cast::Error::refused("INVALID_REQUEST", None)),
            CastReply::Hang => std::future::pending().await,
        }
    }
}

impl CastSession for HeldCast {
    fn state(&self) -> watch::Receiver<CastState> {
        self.state.subscribe()
    }

    async fn seek(&self, position: f64) -> Result<(), google_cast::Error> {
        self.request(format!("seek {position}"), |state| {
            if let Some(media) = state.media.as_mut() {
                media.status.current_time = Some(position);
            }
        })
        .await
    }

    async fn set_volume(&self, level: f64) -> Result<(), google_cast::Error> {
        self.request(format!("volume {level}"), |state| {
            if let Some(receiver) = state.receiver.as_mut() {
                receiver.volume.level = Some(level);
            }
        })
        .await
    }

    async fn set_muted(&self, muted: bool) -> Result<(), google_cast::Error> {
        self.request(format!("muted {muted}"), |state| {
            if let Some(receiver) = state.receiver.as_mut() {
                receiver.volume.muted = Some(muted);
            }
        })
        .await
    }

    async fn refresh(&self) -> Result<(), google_cast::Error> {
        Ok(())
    }

    async fn closed(&self) -> google_cast::Error {
        let mut end = self.end.clone();
        match end.wait_for(Option::is_some).await {
            Ok(reason) => reason.clone().unwrap_or(google_cast::Error::Closed),
            Err(_) => google_cast::Error::Closed,
        }
    }

    async fn close(self) {
        self.record.send_modify(|r| r.close_calls += 1);
        let hangs = self
            .script
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .close_hangs;
        if hangs {
            std::future::pending::<()>().await;
        }
    }
}

impl CastConnector for FakeCast {
    type Session = HeldCast;

    fn connect(
        &self,
        address: IpAddr,
    ) -> impl Future<Output = Result<HeldCast, google_cast::Error>> + Send {
        let script = self.script.clone();
        let record = self.record.clone();
        async move {
            record.send_modify(|r| r.attempts.push((Instant::now(), address)));
            let mut abandoned = CastAbandoned(Some(record.clone()));
            let (answer, start) = {
                let script = script.lock().unwrap_or_else(PoisonError::into_inner);
                (script.answer, script.start.clone())
            };
            let result = match answer {
                CastAnswer::Refuse => Err(google_cast::Error::Io(Arc::new(
                    std::io::ErrorKind::ConnectionRefused.into(),
                ))),
                CastAnswer::Hang => std::future::pending().await,
                CastAnswer::Accept => {
                    let state = Arc::new(watch::channel(start).0);
                    let (end, ended) = watch::channel(None);
                    script
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .sessions
                        .push(FakeCastSession {
                            state: state.clone(),
                            end: Arc::new(end),
                        });
                    record.send_modify(|r| r.open += 1);
                    Ok(HeldCast {
                        state,
                        end: ended,
                        script,
                        record: record.clone(),
                        _closes: CastCloses(record),
                    })
                }
            };
            abandoned.0 = None;
            result
        }
    }
}

/// What the views of the TVs were told, one line each, as `<id> <what>`.
#[derive(Clone, Default)]
pub struct Viewed(Arc<Mutex<Vec<String>>>);

impl Viewed {
    pub fn lines(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn push(&self, line: String) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(line);
    }
}

/// The view of one TV, recording into [`Viewed`].
pub struct TestView {
    id: String,
    viewed: Viewed,
}

impl TvView for TestView {
    /// `<id> connected <manufacturer>`, followed by ` voice` and ` ptt` for what the TV granted.
    fn connected(&mut self, info: &TvInfo) {
        let voice = if info.voice { " voice" } else { "" };
        let ptt = if info.push_to_talk { " ptt" } else { "" };
        self.viewed.push(format!(
            "{} connected {}{voice}{ptt}",
            self.id, info.manufacturer
        ));
    }

    fn report(&mut self, report: &Report) {
        self.viewed
            .push(format!("{} report {:?}", self.id, report.power));
    }

    fn ended(&mut self) {
        self.viewed.push(format!("{} ended", self.id));
    }

    fn released(&mut self) {
        self.viewed.push(format!("{} released", self.id));
    }

    fn cast(&mut self, state: &CastState) {
        let title = state
            .media
            .as_ref()
            .and_then(|media| media.status.metadata.as_ref())
            .and_then(|metadata| metadata.title.clone())
            .unwrap_or_default();
        self.viewed.push(format!("{} cast {title}", self.id));
    }

    fn cast_lost(&mut self) {
        self.viewed.push(format!("{} cast lost", self.id));
    }

    fn push_to_talk_rejected(&mut self) {
        self.viewed
            .push(format!("{} push-to-talk rejected", self.id));
    }

    /// `<id> shield apps <names, by commas>`.
    fn shield_apps(&mut self, apps: &Arc<InstalledApps>) {
        self.viewed.push(format!(
            "{} shield apps {}",
            self.id,
            apps.source_list().join(",")
        ));
    }

    /// `<id> adb lists <names of the inputs>|<names of the apps>`.
    fn adb_lists(&mut self, lists: &Arc<Lists>) {
        let lists = super::adb::text(lists);
        self.viewed.push(format!("{} adb lists {lists}", self.id));
    }
}

/// A button whose push sends the key HOME through the commands of its TV.
struct Press(DeviceCommands);

impl CommandHandler<Button> for Press {
    async fn command(
        &self,
        _: &EntityHandle<Button>,
        _: ButtonCommand,
    ) -> Result<(), CommandError> {
        let home = Command::Key {
            key: "HOME".parse().expect("a key"),
            direction: Direction::Short,
        };
        self.0.send(home).await.map_err(CommandError::from)
    }
}

/// The entities of the tests (design D15): a sensor per TV, which makes the TV used when a
/// Remote subscribes to it, and a button that sends a key.
#[derive(Clone, Default)]
pub struct TestHooks {
    pub viewed: Viewed,
    /// The TVs whose entities were removed.
    pub removed: Arc<Mutex<Vec<String>>>,
    /// The TVs that were updated.
    pub updated: Arc<Mutex<Vec<String>>>,
    /// The commands of each TV that was added, for a test to send through.
    pub commands: Arc<Mutex<HashMap<String, DeviceCommands>>>,
}

impl TestHooks {
    /// The commands of a TV that was added.
    pub fn commands(&self, id: &str) -> DeviceCommands {
        self.commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned()
            .unwrap_or_else(|| panic!("the commands of {id}"))
    }
}

/// The id of the sensor of a TV.
pub fn sensor(id: &str) -> String {
    format!("sensor.{id}")
}

/// The id of the button of a TV.
pub fn button(id: &str) -> String {
    format!("button.{id}")
}

/// Adds the test entities of a TV to its device.
pub async fn add_entities(device: &DeviceHandle, tv: &Tv, commands: DeviceCommands) {
    let state = SensorUpdate::new().state(SensorState::On);
    let entity = Sensor::entity(sensor(tv.id()), tv.name()).with_attributes(state);
    device
        .add_entity(entity, NoCommands)
        .await
        .expect("a sensor");
    device
        .add_entity(Button::entity(button(tv.id()), tv.name()), Press(commands))
        .await
        .expect("a button");
}

impl DeviceHooks for TestHooks {
    type View = TestView;
    /// The identifier of the TV.
    type Entities = String;

    async fn added(&self, device: &DeviceHandle, tv: &Tv, commands: DeviceCommands) -> String {
        self.commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(tv.id().to_owned(), commands.clone());
        add_entities(device, tv, commands).await;
        tv.id().to_owned()
    }

    async fn updated(&self, _: &mut String, _: &DeviceHandle, _: &Tv, new: &Tv) {
        self.updated
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(new.id().to_owned());
    }

    async fn removed(&self, _: String, _: &DeviceHandle, tv: &Tv) {
        self.removed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(tv.id().to_owned());
    }

    fn view(&self, id: &String) -> TestView {
        TestView {
            id: id.clone(),
            viewed: self.viewed.clone(),
        }
    }
}

/// How long after the start of an attempt a [`Slow`] TV is ready for commands: longer than the
/// default connection wait of 1.5 s, within a wait of 3 s (the change connect-wait).
pub const WAKE_UP: Duration = Duration::from_millis(2500);

/// The production network, with each connection to a TV starting [`WAKE_UP`] later: a TV that
/// takes longer to wake up, such as a SHIELD.
#[derive(Clone)]
pub struct Slow(TvNetwork);

impl Slow {
    pub fn new(network: TvNetwork) -> Self {
        Self(network)
    }
}

impl Network for Slow {
    type Requests = <TvNetwork as Network>::Requests;
    type Session = <TvNetwork as Network>::Session;
    type Cast = <TvNetwork as Network>::Cast;
    type Shield = <TvNetwork as Network>::Shield;
    type Adb = <TvNetwork as Network>::Adb;

    fn connect(
        &self,
        address: String,
        identity: Arc<Identity>,
        options: Options,
    ) -> impl Future<Output = Result<Connection<Self::Requests, Self::Session>, Error>> + Send + 'static
    {
        let connecting = self.0.connect(address, identity, options);
        async move {
            tokio::time::sleep(WAKE_UP).await;
            connecting.await
        }
    }

    fn identify(
        &self,
        address: String,
        identity: Arc<Identity>,
    ) -> impl Future<Output = Result<String, Error>> + Send + 'static {
        self.0.identify(address, identity)
    }

    fn search(&self) -> impl Future<Output = Vec<String>> + Send + 'static {
        self.0.search()
    }

    fn cast(&self) -> &Self::Cast {
        self.0.cast()
    }

    fn shield(&self) -> &Self::Shield {
        self.0.shield()
    }

    fn adb(&self) -> &Self::Adb {
        self.0.adb()
    }
}

/// A running driver.
pub struct Driver {
    pub addr: SocketAddr,
    pub handle: IntegrationHandle,
    shutdown: Option<oneshot::Sender<()>>,
    run: tokio::task::JoinHandle<Result<(), ucr_integration::Error>>,
}

impl Driver {
    /// A driver on a free local port. Its heartbeat is long, so that a test may let time pass
    /// without the SDK's test client answering pings.
    pub async fn start() -> Self {
        // Artwork in memory and nothing kept: no test writes a cache into the working directory.
        Self::with_artwork(ArtworkConfig::new().cache_size_mb(0).kept_size_mb(0)).await
    }

    /// A driver that keeps images, the banners of SHIELD apps, in `dir`, as the driver does (16
    /// MB), with its cache in memory.
    pub async fn keeping(dir: &Path) -> Self {
        Self::keeping_at_most(dir, 16).await
    }

    /// The same with another limit of the kept images, in MB.
    pub async fn keeping_at_most(dir: &Path, limit: u32) -> Self {
        let config = ArtworkConfig::new()
            .cache_size_mb(0)
            .cache_dir(dir)
            .kept_size_mb(limit);
        Self::with_artwork(config).await
    }

    async fn with_artwork(artwork: ArtworkConfig) -> Self {
        let integration = Integration::builder(metadata().expect("metadata"))
            .listen(([127, 0, 0, 1], 0))
            .mdns(false)
            .heartbeat(Duration::from_secs(3600), Duration::from_secs(7200))
            .artwork(artwork)
            .bind()
            .await
            .expect("bind");
        let addr = integration.local_addr();
        let handle = integration.handle();
        let (shutdown, stop) = oneshot::channel::<()>();
        let run = tokio::spawn(integration.run_until(async {
            let _ = stop.await;
        }));
        Self {
            addr,
            handle,
            shutdown: Some(shutdown),
            run,
        }
    }

    /// Stops the driver and waits for it.
    pub async fn stop(mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        let _ = tokio::time::timeout(SOON, &mut self.run).await;
    }
}

/// A Remote that subscribes to the entities of the TVs and reads what the driver sent then.
pub async fn remote(driver: &Driver, ids: &[&str]) -> TestRemote {
    subscribed(
        TestRemote::connect(driver.addr).await.expect("connect"),
        ids,
    )
    .await
}

/// As [`remote`], with a test client that waits `timeout` for an answer: longer than the 2 s of
/// its default, for a command that the SDK holds while its device connects.
pub async fn patient_remote(driver: &Driver, ids: &[&str], timeout: Duration) -> TestRemote {
    let remote = TestRemote::builder(driver.addr)
        .timeout(timeout)
        .connect()
        .await
        .expect("connect");
    subscribed(remote, ids).await
}

async fn subscribed(mut remote: TestRemote, ids: &[&str]) -> TestRemote {
    // Read before the subscription, so that the states come as events after it.
    remote
        .request("get_entity_states", None)
        .await
        .expect("states");
    let entities: Vec<String> = ids.iter().flat_map(|id| [sensor(id), button(id)]).collect();
    let subscribe = json!({ "entity_ids": entities });
    let response = remote
        .request("subscribe_events", Some(subscribe))
        .await
        .expect("subscribed");
    assert_eq!(response["code"], 200, "{response}");
    states(&mut remote).await;
    remote
}

/// The states of the sensors in the `entity_change` events until the driver is silent, as
/// `(id of the TV, state)`.
pub async fn states(remote: &mut TestRemote) -> Vec<(String, String)> {
    let mut states = Vec::new();
    while let Ok(message) = tokio::time::timeout(SILENCE, remote.next_message()).await {
        let message = message.expect("a message");
        let data = &message["msg_data"];
        if message["msg"] == "entity_change"
            && let Some(id) = data["entity_id"]
                .as_str()
                .and_then(|id| id.strip_prefix("sensor."))
        {
            let state = data["attributes"]["state"].as_str().unwrap_or_default();
            states.push((id.to_owned(), state.to_owned()));
        }
    }
    states
}

/// The state of the sensor of a TV now, as the Remote reads it.
pub async fn current(remote: &mut TestRemote, id: &str) -> String {
    let response = remote
        .request("get_entity_states", None)
        .await
        .expect("states");
    let sensor = response["msg_data"]
        .as_array()
        .expect("a list")
        .iter()
        .find(|entity| entity["entity_id"] == sensor(id))
        .unwrap_or_else(|| panic!("the sensor of {id}: {response}"))
        .clone();
    sensor["attributes"]["state"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// Pushes the button of a TV and returns the status of the response.
pub async fn push(remote: &mut TestRemote, id: &str) -> Value {
    let push = json!({ "entity_type": "button", "entity_id": button(id), "cmd_id": "push" });
    let response = remote
        .request("entity_command", Some(push))
        .await
        .expect("a response");
    response["code"].clone()
}

/// Lets `duration` of paused time pass, and nothing else.
pub async fn pass(duration: Duration) {
    tokio::time::pause();
    tokio::time::advance(duration).await;
    tokio::time::resume();
}
