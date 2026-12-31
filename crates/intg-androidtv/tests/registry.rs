//! The registry of the device tasks with the SDK's test client `TestRemote` and a store in a directory
//! of its own (design D12 of the change device-connection), and the driver as a program.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::time::{Duration, Instant};

use fake_tv::{SimulatedTv, TvConfig};
use intg_androidtv::device::network::{Network, TvNetwork};
use intg_androidtv::device::registry::{Devices, RESTARTS};
use intg_androidtv::store::{Tv, TvStore};
use support::TestDir;
use support::devices::{
    Answer, Driver, SOON, ScriptedNetwork, Slow, TestHooks, WAKE_UP, current, identity, pass,
    patient_remote, push, remote, tv,
};
use ucr_integration_testing::TestRemote;

const A: &str = "192.0.2.1";
const B: &str = "192.0.2.2";
const TV: &str = "0A1B2C3D4E01";
const OTHER: &str = "0A1B2C3D4E02";

/// A driver whose TVs the registry follows.
struct Running {
    driver: Driver,
    store: TvStore,
    hooks: TestHooks,
    devices: Devices,
    _dir: TestDir,
}

impl Running {
    /// Stores the TVs and starts the registry on the network made for the driver.
    async fn start<N: Network + Clone>(tvs: Vec<Tv>, network: impl FnOnce(&Driver) -> N) -> Self {
        let dir = TestDir::new();
        let (store, _) = TvStore::open(dir.path()).await.expect("a store");
        store.devices().replace(tvs).await.expect("stored");
        let driver = Driver::start().await;
        let hooks = TestHooks::default();
        let devices = Devices::start(
            driver.handle.clone(),
            store.clone(),
            hooks.clone(),
            network(&driver),
        );
        Self {
            driver,
            store,
            hooks,
            devices,
            _dir: dir,
        }
    }

    async fn scripted(tvs: Vec<Tv>, net: &ScriptedNetwork) -> Self {
        Self::start(tvs, |_| net.clone()).await
    }

    /// Stops the registry and the driver.
    async fn stop(self) {
        self.devices.stop().await;
        self.driver.stop().await;
    }
}

/// The ids of the entities a Remote can configure.
async fn available(remote: &mut TestRemote) -> Vec<String> {
    let response = remote
        .request("get_available_entities", None)
        .await
        .expect("entities");
    let mut ids: Vec<String> = response["msg_data"]["available_entities"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|entity| entity["entity_id"].as_str().expect("an id").to_owned())
        .collect();
    ids.sort();
    ids
}

/// Waits until the Remote can configure these entities.
async fn wait_available(remote: &mut TestRemote, expected: &[String]) {
    for _ in 0..100 {
        if available(remote).await == expected {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("available: {:?}", available(remote).await);
}

fn entities(ids: &[&str]) -> Vec<String> {
    let mut entities: Vec<String> = ids
        .iter()
        .flat_map(|id| [format!("button.{id}"), format!("sensor.{id}")])
        .collect();
    entities.sort();
    entities
}

#[tokio::test]
async fn a_stored_tv_and_a_tv_added_later_get_a_device_and_a_task() {
    let net = ScriptedNetwork::default();
    net.answer(A, Answer::Accept);
    net.answer(B, Answer::Accept);
    let running = Running::scripted(vec![tv(TV, A)], &net).await;
    let mut first = TestRemote::connect(running.driver.addr)
        .await
        .expect("connect");
    wait_available(&mut first, &entities(&[TV])).await;

    running
        .store
        .devices()
        .add_or_update(tv(OTHER, B))
        .await
        .expect("stored");
    wait_available(&mut first, &entities(&[OTHER, TV])).await;

    let mut remote = remote(&running.driver, &[TV, OTHER]).await;
    net.wait_for(|r| r.open == 2).await;
    assert_eq!(push(&mut remote, OTHER).await, 200);
    assert_eq!(push(&mut remote, TV).await, 200);
    running.stop().await;
}

#[tokio::test]
async fn an_address_changed_in_the_store_reaches_the_task() {
    let net = ScriptedNetwork::default();
    net.answer(B, Answer::Accept);
    let running = Running::scripted(vec![tv(TV, A)], &net).await;
    let mut remote = remote(&running.driver, &[TV]).await;
    net.attempts(1).await;

    running.store.set_address(TV, B).await.expect("stored");
    let record = net.wait_for(|r| r.open == 1).await;
    assert_eq!(record.attempts.last().expect("an attempt").1, B);
    assert_eq!(push(&mut remote, TV).await, 200);
    assert!(
        running
            .hooks
            .updated
            .lock()
            .expect("updated")
            .contains(&TV.to_owned())
    );
    running.stop().await;
}

#[tokio::test]
async fn a_removed_tv_closes_its_connection_and_its_device_is_removed() {
    let net = ScriptedNetwork::default();
    net.answer(A, Answer::Accept);
    let running = Running::scripted(vec![tv(TV, A), tv(OTHER, B)], &net).await;
    let mut remote = remote(&running.driver, &[TV]).await;
    net.wait_for(|r| r.open == 1).await;

    running.store.devices().remove(TV).await.expect("removed");
    net.wait_for(|r| r.open == 0).await;
    wait_available(&mut remote, &entities(&[OTHER])).await;
    assert_eq!(*running.hooks.removed.lock().expect("removed"), [TV]);
    pass(Duration::from_secs(60)).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(net.record().attempts.len(), 1);
    running.stop().await;
}

#[tokio::test]
async fn a_task_that_panics_is_started_again_and_left_after_the_fourth_panic() {
    let net = ScriptedNetwork::default();
    net.answer(A, Answer::Panic);
    let running = Running::scripted(vec![tv(TV, A)], &net).await;
    let mut remote = remote(&running.driver, &[TV]).await;

    // The first task and each one started again make an attempt, which panics.
    net.attempts(RESTARTS + 1).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(net.record().attempts.len(), RESTARTS + 1);
    assert_eq!(current(&mut remote, TV).await, "UNAVAILABLE");
    assert_eq!(push(&mut remote, TV).await, 503);

    // A change of the record starts a task again.
    net.answer(A, Answer::Accept);
    running
        .store
        .devices()
        .update(TV, |tv| tv.set_name("Living room"))
        .await
        .expect("stored");
    net.wait_for(|r| r.attempts.len() == RESTARTS + 2 && r.open == 1)
        .await;
    assert_eq!(push(&mut remote, TV).await, 200);
    running.stop().await;
}

#[tokio::test]
async fn stop_closes_the_sessions_of_the_simulated_tv_within_two_seconds() {
    let simulated = SimulatedTv::start(TvConfig::default()).await;
    let id = simulated.device_id();
    let mut record = Tv::new(&id);
    record.set_address(simulated.address());
    record.set_identity(Some(identity()));
    let (remote_port, pairing_port) = (simulated.remote_port(), simulated.pairing_port());
    let running = Running::start(vec![record], |driver| {
        TvNetwork::new(driver.handle.discovery()).with_ports(remote_port, pairing_port)
    })
    .await;
    let _remote = remote(&running.driver, &[&id]).await;
    tokio::time::timeout(SOON, simulated.wait_for(|r| r.open == 1))
        .await
        .expect("connected");

    let started = tokio::time::Instant::now();
    running.devices.stop().await;
    tokio::time::timeout(Duration::from_secs(2), simulated.wait_for(|r| r.open == 0))
        .await
        .expect("closed in time");
    assert!(started.elapsed() < Duration::from_secs(2));
    running.driver.stop().await;
}

/// The driver as a program: it starts with two stored TVs that cannot be reached and a
/// configuration directory without profiles and app tables, offers their media players to a
/// Remote, and ends when it is asked to ("The driver starts without the network and without a
/// TV").
#[cfg(unix)]
#[tokio::test]
async fn the_driver_starts_and_stops_with_two_stored_tvs_and_no_network() {
    use std::process::{Command, Stdio};

    let dir = TestDir::new();
    {
        let (store, _) = TvStore::open(dir.path()).await.expect("a store");
        store
            .devices()
            .replace(vec![tv(TV, A), tv(OTHER, B)])
            .await
            .expect("stored");
    }
    let stored = dir.read("devices.json");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a free port")
        .port();
    let mut driver = Command::new(env!("CARGO_BIN_EXE_intg-androidtv"))
        .env("UC_CONFIG_HOME", dir.path())
        .env("UC_DATA_HOME", dir.path())
        .env("UC_INTEGRATION_INTERFACE", "127.0.0.1")
        .env("UC_INTEGRATION_HTTP_PORT", port.to_string())
        .env("UC_DISABLE_MDNS_PUBLISH", "true")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the driver starts");

    let address = ([127, 0, 0, 1], port).into();
    let mut remote = None;
    for _ in 0..200 {
        if let Ok(connected) = TestRemote::connect(address).await {
            remote = Some(connected);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut remote = remote.expect("the driver answers a Remote");
    let version = remote
        .request("get_driver_version", None)
        .await
        .expect("the version");
    assert_eq!(version["code"], 200);
    // A media player for each stored TV, with the TV's identifier (the change media-player), and
    // a remote entity (the change remote-entity).
    let expected = [
        TV.to_owned(),
        OTHER.to_owned(),
        format!("remote.{TV}"),
        format!("remote.{OTHER}"),
    ];
    wait_available(&mut remote, &expected).await;

    let killed = Command::new("kill")
        .args(["-TERM", &driver.id().to_string()])
        .status()
        .expect("kill");
    assert!(killed.success());
    let mut status = None;
    for _ in 0..100 {
        if let Some(exited) = driver.try_wait().expect("the status") {
            status = Some(exited);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let Some(status) = status else {
        let _ = driver.kill();
        panic!("the driver did not end in time");
    };
    assert!(status.success(), "{status}");
    // Nothing connected, nothing stored.
    assert_eq!(dir.read("devices.json"), stored);
}

// The connection wait of each TV (the change connect-wait): the registry gives the SDK each TV's
// value, so a key press that wakes the Remote waits as long as that TV's option says
// (`connection-lifecycle` "A key press that wakes the Remote reaches the TV").

/// The registry with the simulated TV, stored with `connect_wait_ms`, behind the slow network.
async fn slow_tv(simulated: &SimulatedTv, connect_wait_ms: u16) -> Running {
    let mut record = Tv::new(simulated.device_id());
    record.set_address(simulated.address());
    record.set_identity(Some(identity()));
    record.options_mut().set_connect_wait_ms(connect_wait_ms);
    // Known, so that its first connection does not connect once more.
    record.set_supports_voice(true);
    let (remote_port, pairing_port) = (simulated.remote_port(), simulated.pairing_port());
    Running::start(vec![record], |driver| {
        Slow::new(TvNetwork::new(driver.handle.discovery()).with_ports(remote_port, pairing_port))
    })
    .await
}

/// A test client that waits longer for an answer than the SDK holds a command.
async fn patient(running: &Running, ids: &[&str]) -> TestRemote {
    patient_remote(&running.driver, ids, Duration::from_secs(10)).await
}

/// Waits until the task of `id` told its view `times` times that the TV is connected.
async fn wait_connected(running: &Running, id: &str, times: usize) {
    let line = format!("{id} connected");
    let connected = || {
        let lines = running.hooks.viewed.lines();
        lines.iter().filter(|l| l.starts_with(&line)).count() >= times
    };
    support::eventually("the TV is connected", connected).await;
}

/// Waits until the registry passed a change of `id` on.
async fn wait_updated(running: &Running, id: &str) {
    let updated = || {
        let updated = running.hooks.updated.lock().expect("updated");
        updated.contains(&id.to_owned())
    };
    support::eventually("the change reached the registry", updated).await;
}

/// The Remote enters standby, and the simulated TV's connection is closed.
async fn standby(remote: &mut TestRemote, simulated: &SimulatedTv) {
    remote
        .send_event("enter_standby", None)
        .await
        .expect("sent");
    tokio::time::timeout(SOON, simulated.wait_for(|r| r.open == 0))
        .await
        .expect("closed in standby");
}

/// A key press that wakes the Remote: its answer and how long it took.
async fn waking_press(remote: &mut TestRemote, id: &str) -> (serde_json::Value, Duration) {
    let started = Instant::now();
    let code = push(remote, id).await;
    (code, started.elapsed())
}

/// Spec `connection-lifecycle` "A TV that wakes up slowly": with a wait of 3000 ms the key press
/// that wakes the Remote waits for the TV, which is ready 2.5 s later, and reaches it.
#[tokio::test]
async fn a_tv_that_wakes_up_slowly_gets_the_waking_key_within_its_longer_wait() {
    let simulated = SimulatedTv::start(TvConfig::default()).await;
    let id = simulated.device_id();
    let running = slow_tv(&simulated, 3000).await;
    let mut remote = patient(&running, &[&id]).await;
    wait_connected(&running, &id, 1).await;
    standby(&mut remote, &simulated).await;

    let (code, waited) = waking_press(&mut remote, &id).await;
    assert_eq!(code, 200, "after {waited:?}");
    assert!(waited >= WAKE_UP, "{waited:?}");
    let record = tokio::time::timeout(SOON, simulated.wait_for(|r| r.keys.len() == 1))
        .await
        .expect("the key arrives");
    assert_eq!(record.sessions, 2, "{record:?}");
    running.stop().await;
}

/// Spec `driver-setup` "Only that TV": a TV with the default wait next to one with 3000 ms is
/// answered "service unavailable" after its own 1.5 s; the other after its 3 s.
#[tokio::test]
async fn each_tv_holds_the_waking_key_press_by_its_own_wait() {
    let net = ScriptedNetwork::default();
    net.answer(A, Answer::Accept);
    net.answer(B, Answer::Accept);
    let mut longer = tv(TV, A);
    longer.options_mut().set_connect_wait_ms(3000);
    let running = Running::scripted(vec![longer, tv(OTHER, B)], &net).await;
    let mut remote = patient(&running, &[TV, OTHER]).await;
    wait_connected(&running, TV, 1).await;
    wait_connected(&running, OTHER, 1).await;
    remote
        .send_event("enter_standby", None)
        .await
        .expect("sent");
    net.wait_for(|r| r.open == 0).await;

    // Neither TV answers after the wake.
    net.answer(A, Answer::Hang);
    net.answer(B, Answer::Hang);
    let (code, waited) = waking_press(&mut remote, OTHER).await;
    assert_eq!(code, 503);
    let default = Duration::from_millis(1500);
    let margin = Duration::from_millis(100);
    assert!(
        waited >= default - margin && waited < Duration::from_millis(2500),
        "{waited:?}"
    );
    let (code, waited) = waking_press(&mut remote, TV).await;
    assert_eq!(code, 503);
    let longer = Duration::from_millis(3000);
    assert!(
        waited >= longer - margin && waited < Duration::from_secs(5),
        "{waited:?}"
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(net.record().keys.is_empty());
    running.stop().await;
}

/// Spec `connection-lifecycle` "No wait": a TV with a wait of 0 answers the key press that wakes
/// the Remote "service unavailable" at once, and the key is not sent later.
#[tokio::test]
async fn a_tv_without_a_wait_answers_the_waking_key_press_at_once() {
    let net = ScriptedNetwork::default();
    net.answer(A, Answer::Accept);
    let mut none = tv(TV, A);
    none.options_mut().set_connect_wait_ms(0);
    let running = Running::scripted(vec![none], &net).await;
    let mut remote = patient(&running, &[TV]).await;
    wait_connected(&running, TV, 1).await;
    remote
        .send_event("enter_standby", None)
        .await
        .expect("sent");
    net.wait_for(|r| r.open == 0).await;

    net.answer(A, Answer::Hang);
    let (code, waited) = waking_press(&mut remote, TV).await;
    assert_eq!(code, 503);
    assert!(waited < Duration::from_millis(500), "{waited:?}");
    // Not later either, also after the default wait would have run out.
    tokio::time::sleep(Duration::from_millis(1600)).await;
    assert!(net.record().keys.is_empty());
    running.stop().await;
}

/// Spec `driver-setup` "A longer wait": a wait changed in the store applies to the next key press
/// that wakes the Remote, without a restart.
#[tokio::test]
async fn a_changed_wait_applies_to_the_next_waking_key_press_without_a_restart() {
    let simulated = SimulatedTv::start(TvConfig::default()).await;
    let id = simulated.device_id();
    let running = slow_tv(&simulated, 1500).await;
    let mut remote = patient(&running, &[&id]).await;
    wait_connected(&running, &id, 1).await;

    running
        .store
        .devices()
        .update(&id, |tv| tv.options_mut().set_connect_wait_ms(3000))
        .await
        .expect("stored");
    wait_updated(&running, &id).await;
    standby(&mut remote, &simulated).await;
    let (code, waited) = waking_press(&mut remote, &id).await;
    assert_eq!(code, 200, "after {waited:?}");
    assert!(waited >= WAKE_UP, "{waited:?}");
    tokio::time::timeout(SOON, simulated.wait_for(|r| r.keys.len() == 1))
        .await
        .expect("the key arrives");
    running.stop().await;
}

/// A restore that sets a wait of 3000 ms for a configured TV applies it the same way
/// (`device-configuration` "Backup and restore").
#[tokio::test]
async fn a_restored_wait_applies_to_the_next_waking_key_press_without_a_restart() {
    let simulated = SimulatedTv::start(TvConfig::default()).await;
    let id = simulated.device_id();
    let running = slow_tv(&simulated, 1500).await;
    let mut remote = patient(&running, &[&id]).await;
    wait_connected(&running, &id, 1).await;

    // The SDK's restore replaces the stored TVs.
    let mut restored = running.store.get(&id).expect("stored");
    restored.options_mut().set_connect_wait_ms(3000);
    running
        .store
        .devices()
        .replace(vec![restored])
        .await
        .expect("restored");
    wait_updated(&running, &id).await;
    standby(&mut remote, &simulated).await;
    let (code, waited) = waking_press(&mut remote, &id).await;
    assert_eq!(code, 200, "after {waited:?}");
    assert!(waited >= WAKE_UP, "{waited:?}");
    tokio::time::timeout(SOON, simulated.wait_for(|r| r.keys.len() == 1))
        .await
        .expect("the key arrives");
    running.stop().await;
}

/// Spec `device-pairing` "A key press while voice support is added": the connection that finds the voice support is replaced by one that asks for voice. The key press that
/// woke the Remote reaches the TV on the second one.
#[tokio::test]
async fn a_waking_key_press_is_not_lost_when_the_connection_adds_voice_support() {
    let simulated = SimulatedTv::start(TvConfig::default()).await;
    let id = simulated.device_id();
    let mut record = Tv::new(id.clone());
    record.set_address(simulated.address());
    record.set_identity(Some(identity()));
    record.options_mut().set_connect_wait_ms(3000);
    record.set_supports_voice(true);
    let ports = (simulated.remote_port(), simulated.pairing_port());
    let running = Running::start(vec![record], |driver| {
        TvNetwork::new(driver.handle.discovery()).with_ports(ports.0, ports.1)
    })
    .await;
    let mut remote = patient(&running, &[&id]).await;
    wait_connected(&running, &id, 1).await;
    standby(&mut remote, &simulated).await;

    // As a TV restored from a backup of a driver without voice.
    let devices = running.store.devices();
    let without = |tv: &mut Tv| tv.set_supports_voice(false);
    devices.update(&id, without).await.expect("stored");
    wait_updated(&running, &id).await;
    let (code, waited) = waking_press(&mut remote, &id).await;
    assert_eq!(code, 200, "after {waited:?}");
    let record = tokio::time::timeout(SOON, simulated.wait_for(|r| r.keys.len() == 1))
        .await
        .expect("the key arrives");
    assert_eq!(
        record.sessions, 3,
        "one before, and two after the standby: {record:?}"
    );
    assert!(running.store.get(&id).expect("stored").supports_voice());
    running.stop().await;
}
