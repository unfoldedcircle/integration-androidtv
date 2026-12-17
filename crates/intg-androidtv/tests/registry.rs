//! The registry of the device tasks with the SDK's test client `RemoteSimulator` and a store in a directory
//! of its own (design D12 of the change device-connection), and the driver as a program.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::time::Duration;

use fake_tv::{SimulatedTv, TvConfig};
use intg_androidtv::device::network::{Network, TvNetwork};
use intg_androidtv::device::registry::{Devices, RESTARTS};
use intg_androidtv::store::{Tv, TvStore};
use support::TestDir;
use support::devices::{
    Answer, Driver, SOON, ScriptedNetwork, TestHooks, current, identity, pass, push, remote, tv,
};
use ucr_integration_testing::RemoteSimulator;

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
async fn available(remote: &mut RemoteSimulator) -> Vec<String> {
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
async fn wait_available(remote: &mut RemoteSimulator, expected: &[String]) {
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
    let mut first = RemoteSimulator::connect(running.driver.addr)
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
        if let Ok(connected) = RemoteSimulator::connect(address).await {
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
