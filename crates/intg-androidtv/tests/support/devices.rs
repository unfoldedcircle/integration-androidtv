//! Helpers of the tests of the device task and the registry: a network scripted in memory, test
//! entities through the hooks (design D15 of the change device-connection), and a driver with
//! the SDK's test client `RemoteSimulator`.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use androidtv_remote::keycode::{Direction, KeyCode};
use androidtv_remote::session::{Options, State};
use androidtv_remote::{Error, Identity};
use intg_androidtv::device::commands::{Command, DeviceCommands};
use intg_androidtv::device::machine::{Report, TvInfo};
use intg_androidtv::device::network::{Connection, Network, TvRequests, TvSession};
use intg_androidtv::device::view::{DeviceHooks, TvView};
use intg_androidtv::metadata;
use intg_androidtv::store::{StoredIdentity, Tv};
use serde_json::{Value, json};
use tokio::sync::{oneshot, watch};
use tokio::time::Instant;
use ucr_integration::entity::{
    Button, ButtonCommand, CommandError, CommandHandler, EntityHandle, NoCommands, Sensor,
    SensorState, SensorUpdate,
};
use ucr_integration::{DeviceHandle, Integration, IntegrationHandle};
use ucr_integration_testing::RemoteSimulator;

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
    /// `app <link>`, and `closed` when the driver dropped a session.
    pub wire: Vec<(Instant, String)>,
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
}

impl ScriptedSession {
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
}

/// A network in memory: each address answers as the test says, the certificates carry the
/// identifiers the test gives them, and a search finds the addresses the test lists.
#[derive(Clone, Default)]
pub struct ScriptedNetwork {
    script: Arc<Mutex<Script>>,
    record: Arc<watch::Sender<Record>>,
}

impl ScriptedNetwork {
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
        if !self.open.load(Ordering::SeqCst) {
            return Err(Error::Lost(Box::new(Error::ConnectionClosed)));
        }
        self.record
            .send_modify(|r| r.wire.push((Instant::now(), format!("app {app}"))));
        Ok(())
    }
}

impl Network for ScriptedNetwork {
    type Requests = ScriptedRequests;
    type Session = HeldSession;

    fn connect(
        &self,
        address: String,
        _: Arc<Identity>,
        _: Options,
    ) -> impl Future<Output = Result<Connection<ScriptedRequests, HeldSession>, Error>> + Send + 'static
    {
        let script = self.script.clone();
        let record = self.record.clone();
        async move {
            record.send_modify(|r| r.attempts.push((Instant::now(), address.clone())));
            let mut dropped = Dropped(Some(record.clone()));
            let (answer, identifier) = {
                let script = script.lock().unwrap_or_else(PoisonError::into_inner);
                let answer = script.answers.get(&address).copied();
                (answer, script.certificates.get(&address).cloned())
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
                    let session = ScriptedSession {
                        state: Arc::new(state),
                        end: Arc::new(end),
                        open: open.clone(),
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
                    Ok(Connection {
                        info: TvInfo {
                            manufacturer: "Acme".to_owned(),
                            model: "Scripted".to_owned(),
                            identifier,
                        },
                        requests: ScriptedRequests {
                            open,
                            record: record.clone(),
                        },
                        state: state_rx,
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
    fn connected(&mut self, info: &TvInfo) {
        self.viewed
            .push(format!("{} connected {}", self.id, info.manufacturer));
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
        let integration = Integration::builder(metadata().expect("metadata"))
            .listen(([127, 0, 0, 1], 0))
            .mdns(false)
            .heartbeat(Duration::from_secs(3600), Duration::from_secs(7200))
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
pub async fn remote(driver: &Driver, ids: &[&str]) -> RemoteSimulator {
    let mut remote = RemoteSimulator::connect(driver.addr)
        .await
        .expect("connect");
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
pub async fn states(remote: &mut RemoteSimulator) -> Vec<(String, String)> {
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
pub async fn current(remote: &mut RemoteSimulator, id: &str) -> String {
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
pub async fn push(remote: &mut RemoteSimulator, id: &str) -> Value {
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
