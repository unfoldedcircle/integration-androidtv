//! The remote entity of a TV with the SDK's test client `RemoteSimulator` and the simulated TV over TLS
//! (`remote-entity`; tasks 6.5 of the change remote-entity): the entity a Remote gets, its
//! commands with their results and what reaches the TV, held buttons, and its state.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::path::Path;
use std::time::{Duration, Instant};

use androidtv_remote::keycode::Direction;
use fake_tv::{Rejection, SimulatedTv, TvConfig};
use intg_androidtv::apps::Apps;
use intg_androidtv::device::network::TvNetwork;
use intg_androidtv::device::registry::Devices;
use intg_androidtv::entities::MediaPlayers;
use intg_androidtv::profiles::Profiles;
use intg_androidtv::store::{Tv, TvStore};
use serde_json::{Value, json};
use support::TestDir;
use support::devices::{Driver, SILENCE, identity};
use ucr_integration_testing::RemoteSimulator;

/// How long a test waits for something that happens soon.
const SOON: Duration = Duration::from_secs(5);
/// What real time may add to a planned time in these tests.
const SLACK: Duration = Duration::from_millis(150);

const SHORT: i32 = Direction::Short as i32;
const START: i32 = Direction::StartLong as i32;
const END: i32 = Direction::EndLong as i32;

const UP: i32 = 19;
const DOWN: i32 = 20;
const CENTER: i32 = 23;
const VOLUME_DOWN: i32 = 25;
const HOME: i32 = 3;

/// A driver with the shipped profiles and app tables, following a store with one TV.
struct Running {
    driver: Driver,
    store: TvStore,
    devices: Devices,
    /// The identifier of the TV.
    id: String,
    _dir: TestDir,
}

impl Running {
    /// The driver for the simulated TV, stored as an NVIDIA SHIELD.
    async fn start(tv: &SimulatedTv) -> Self {
        let mut record = Tv::new(tv.device_id());
        record.set_name("Living room");
        record.set_address(tv.address());
        record.set_identity(Some(identity()));
        record.set_manufacturer("NVIDIA");
        record.set_model("SHIELD Android TV");
        Self::with(record, tv.remote_port(), tv.pairing_port()).await
    }

    async fn with(record: Tv, remote_port: u16, pairing_port: u16) -> Self {
        let dir = TestDir::new();
        let (store, _) = TvStore::open(dir.path()).await.expect("a store");
        let id = record.id().to_owned();
        store.devices().replace(vec![record]).await.expect("stored");
        let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
        let hooks = MediaPlayers::new(Profiles::load(&config), Apps::load(&config));
        let driver = Driver::start().await;
        let network =
            TvNetwork::new(driver.handle.discovery()).with_ports(remote_port, pairing_port);
        let devices = Devices::start(driver.handle.clone(), store.clone(), hooks, network);
        Self {
            driver,
            store,
            devices,
            id,
            _dir: dir,
        }
    }

    /// The identifier of the remote entity.
    fn remote_id(&self) -> String {
        format!("remote.{}", self.id)
    }

    async fn remote(&self) -> RemoteSimulator {
        RemoteSimulator::connect(self.driver.addr)
            .await
            .expect("connect")
    }

    async fn stop(self) {
        self.devices.stop().await;
        self.driver.stop().await;
    }
}

/// The entity `id` in the available entities, once it is there.
async fn available(remote: &mut RemoteSimulator, id: &str) -> Value {
    for _ in 0..100 {
        let response = remote
            .request("get_available_entities", None)
            .await
            .expect("entities");
        let found = response["msg_data"]["available_entities"]
            .as_array()
            .expect("a list")
            .iter()
            .find(|entity| entity["entity_id"] == id)
            .cloned();
        if let Some(found) = found {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("no entity {id}");
}

/// The state of an entity now; `null` when the Remote does not subscribe to it.
async fn state(remote: &mut RemoteSimulator, id: &str) -> Value {
    let response = remote
        .request("get_entity_states", None)
        .await
        .expect("states");
    response["msg_data"]
        .as_array()
        .expect("a list")
        .iter()
        .find(|entity| entity["entity_id"] == id)
        .map(|entity| entity["attributes"]["state"].clone())
        .unwrap_or_default()
}

/// Waits until the state of an entity is `expected`.
async fn wait_state(remote: &mut RemoteSimulator, id: &str, expected: &str) {
    for _ in 0..250 {
        if state(remote, id).await == expected {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("{id}: {}", state(remote, id).await);
}

async fn subscribe(remote: &mut RemoteSimulator, ids: &[&str]) {
    let response = remote
        .request("subscribe_events", Some(json!({ "entity_ids": ids })))
        .await
        .expect("subscribed");
    assert_eq!(response["code"], 200, "{response}");
}

/// The message of a command of an entity.
fn message(kind: &str, id: &str, cmd: &str, params: Option<Value>) -> Value {
    let mut data = json!({ "entity_type": kind, "entity_id": id, "cmd_id": cmd });
    if let Some(params) = params {
        data["params"] = params;
    }
    data
}

/// Sends a command to the remote entity; the status of the response.
async fn command(remote: &mut RemoteSimulator, id: &str, cmd: &str, params: Option<Value>) -> i64 {
    let data = message("remote", id, cmd, params);
    let response = remote
        .request("entity_command", Some(data))
        .await
        .expect("a response");
    response["code"].as_i64().unwrap_or_default()
}

/// `send_cmd` of `key` with `press: true`, as the remote screen sends a held button.
fn held(key: &str) -> Option<Value> {
    Some(json!({ "command": key, "repeat": 4, "press": true }))
}

/// The keys the TV received, as `(code, direction)`, once there are `count`; a little later, so
/// that one more would be seen too.
async fn keys(tv: &SimulatedTv, count: usize) -> Vec<(i32, i32)> {
    tokio::time::timeout(SOON, tv.wait_for(|r| r.keys.len() >= count))
        .await
        .unwrap_or_else(|_| panic!("{count} keys: {:?}", tv.record().keys));
    tokio::time::sleep(Duration::from_millis(100)).await;
    tv.record()
        .keys
        .iter()
        .map(|press| (press.key_code, press.direction))
        .collect()
}

/// Records when each key that arrives at the TV from now on arrives, until `until` passed.
async fn arrivals(tv: &SimulatedTv, until: Duration) -> Vec<((i32, i32), Instant)> {
    let before = tv.record().keys.len();
    let mut seen: Vec<((i32, i32), Instant)> = Vec::new();
    let end = Instant::now() + until;
    while Instant::now() < end {
        let have = before + seen.len();
        let wait = tokio::time::timeout(
            end.saturating_duration_since(Instant::now()),
            tv.wait_for(|r| r.keys.len() > have),
        )
        .await;
        let Ok(record) = wait else {
            break;
        };
        let now = Instant::now();
        seen.extend(
            record.keys[have..]
                .iter()
                .map(|press| ((press.key_code, press.direction), now)),
        );
    }
    seen
}

/// The simulated TV, its driver, and a Remote that uses the remote entity, connected.
async fn shield() -> (SimulatedTv, Running, RemoteSimulator) {
    let tv = SimulatedTv::start(TvConfig {
        manufacturer: "NVIDIA".to_owned(),
        model: "SHIELD Android TV".to_owned(),
        ..TvConfig::default()
    })
    .await;
    let running = Running::start(&tv).await;
    let mut remote = running.remote().await;
    let id = running.remote_id();
    available(&mut remote, &id).await;
    subscribe(&mut remote, &[&id]).await;
    tokio::time::timeout(SOON, tv.wait_for(|r| r.open == 1))
        .await
        .expect("connected");
    wait_state(&mut remote, &id, "ON").await;
    (tv, running, remote)
}

#[tokio::test]
async fn the_remote_gets_a_remote_entity_next_to_the_media_player() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let running = Running::start(&tv).await;
    let mut remote = running.remote().await;
    let entity = available(&mut remote, &running.remote_id()).await;
    assert_eq!(entity["entity_type"], "remote");
    assert_eq!(entity["name"]["en"], "Living room Remote");
    assert_eq!(entity["name"]["de_DE"], "Living room Fernbedienung");
    let features = entity["features"].as_array().expect("features");
    for feature in ["send_cmd", "on_off", "toggle", "stop_send"] {
        assert!(features.contains(&json!(feature)), "{feature}: {entity}");
    }
    let options = &entity["options"];
    assert!(
        options["simple_commands"]
            .as_array()
            .expect("simple commands")
            .contains(&json!("APP_SWITCHER"))
    );
    assert!(options["button_mapping"].is_array(), "{options}");
    assert_eq!(options["user_interface"]["pages"][1]["page_id"], "numbers");
    let player = available(&mut remote, &running.id).await;
    assert_eq!(player["entity_type"], "media_player");
    running.stop().await;
}

#[tokio::test]
async fn commands_reach_the_tv_and_a_bad_one_sends_nothing() {
    let (tv, running, mut remote) = shield().await;
    let id = running.remote_id();
    let up = Some(json!({ "command": "CURSOR_UP" }));
    assert_eq!(command(&mut remote, &id, "send_cmd", up).await, 200);
    assert_eq!(keys(&tv, 1).await, [(UP, SHORT)]);

    // A hold of one second is a native long press.
    let hold = Some(json!({ "command": "CURSOR_ENTER", "hold": 1000 }));
    let started = Instant::now();
    let (status, seen) = tokio::join!(
        command(&mut remote, &id, "send_cmd", hold),
        arrivals(&tv, Duration::from_millis(1500))
    );
    assert_eq!(status, 200);
    let [((CENTER, START), start), ((CENTER, END), end)] = seen[..] else {
        panic!("{seen:?}");
    };
    let held = end - start;
    assert!(
        held >= Duration::from_millis(1000) - SLACK && held <= Duration::from_millis(1000) + SLACK,
        "held {held:?}"
    );
    // Answered after the end (a hold is no repetition), within the bound.
    assert!(started.elapsed() < Duration::from_secs(3));

    // An unknown name refuses the whole sequence.
    let sequence = Some(json!({ "sequence": ["HOME", "MAKE_COFFEE"] }));
    assert_eq!(
        command(&mut remote, &id, "send_cmd_sequence", sequence).await,
        400
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(tv.record().keys.len(), 3, "nothing more");
    running.stop().await;
}

#[tokio::test]
async fn a_long_repetition_is_answered_before_its_second_press() {
    let (tv, running, mut remote) = shield().await;
    let id = running.remote_id();
    let down = Some(json!({ "command": "CURSOR_DOWN", "repeat": 10, "delay": 500 }));
    assert_eq!(command(&mut remote, &id, "send_cmd", down).await, 200);
    assert!(tv.record().keys.len() <= 1, "{:?}", tv.record().keys);
    // A release without a held button ends the rest.
    assert_eq!(command(&mut remote, &id, "stop_send", None).await, 200);
    let stopped = tv.record().keys.len();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let received = tv.record().keys;
    assert!(received.len() <= stopped + 1, "{received:?}");
    assert!(received.iter().all(|press| press.key_code == DOWN));
    running.stop().await;
}

#[tokio::test]
async fn a_held_button_of_the_activity_screen_stops_soon_after_its_last_command() {
    let (tv, running, mut remote) = shield().await;
    let id = running.remote_id();
    let volume = || {
        Some(message(
            "remote",
            &id,
            "send_cmd",
            Some(json!({ "command": "VOLUME_DOWN", "repeat": 4 })),
        ))
    };
    // Five times, 100 ms apart, without waiting for the answers.
    let watch = arrivals(&tv, Duration::from_millis(2500));
    let send = async {
        let mut ids = Vec::new();
        let mut last = Instant::now();
        for n in 0..5 {
            if n > 0 {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            ids.push(
                remote
                    .send_request("entity_command", volume())
                    .await
                    .expect("sent"),
            );
            last = Instant::now();
        }
        for request in ids {
            let response = remote.expect_response(request).await.expect("a response");
            assert_eq!(response["code"], 200, "{response}");
        }
        last
    };
    let (seen, last) = tokio::join!(watch, send);
    let presses: Vec<Instant> = seen
        .iter()
        .filter(|(key, _)| *key == (VOLUME_DOWN, SHORT))
        .map(|(_, at)| *at)
        .collect();
    assert!(presses.len() >= 4, "{seen:?}");
    let after = presses
        .last()
        .expect("a press")
        .saturating_duration_since(last);
    assert!(
        after <= Duration::from_millis(800) + SLACK,
        "the last press {after:?} after the last command"
    );
    // Without a burst: the presses keep the pace of 200 ms.
    for pair in presses.windows(2) {
        assert!(
            pair[1] - pair[0] >= Duration::from_millis(200) - SLACK,
            "{presses:?}"
        );
    }

    // And a `stop_send` after the third ends it at once.
    let before = tv.record().keys.len();
    for _ in 0..3 {
        let status = remote
            .request("entity_command", volume())
            .await
            .expect("a response");
        assert_eq!(status["code"], 200);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(command(&mut remote, &id, "stop_send", None).await, 200);
    let stopped = Instant::now();
    let later = arrivals(&tv, Duration::from_millis(1000)).await;
    assert!(
        later
            .iter()
            .all(|(_, at)| at.saturating_duration_since(stopped) < Duration::from_millis(50)),
        "after the stop: {later:?}"
    );
    assert!(tv.record().keys.len() > before);
    running.stop().await;
}

#[tokio::test]
async fn a_held_button_is_one_long_press_until_its_release() {
    let (tv, running, mut remote) = shield().await;
    let id = running.remote_id();
    for n in 0..5 {
        if n > 0 {
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        assert_eq!(
            command(&mut remote, &id, "send_cmd", held("CURSOR_ENTER")).await,
            200
        );
    }
    assert_eq!(keys(&tv, 1).await, [(CENTER, START)], "one start");
    assert_eq!(command(&mut remote, &id, "stop_send", None).await, 200);
    assert_eq!(keys(&tv, 2).await, [(CENTER, START), (CENTER, END)]);
    // With nothing held or running, `stop_send` is answered all the same.
    assert_eq!(command(&mut remote, &id, "stop_send", None).await, 200);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(tv.record().keys.len(), 2);
    running.stop().await;
}

#[tokio::test]
async fn a_hold_without_a_keep_alive_ends_after_300_ms() {
    let (tv, running, mut remote) = shield().await;
    let id = running.remote_id();
    let started = Instant::now();
    assert_eq!(
        command(&mut remote, &id, "send_cmd", held("CURSOR_DOWN")).await,
        200
    );
    assert_eq!(keys(&tv, 2).await, [(DOWN, START), (DOWN, END)]);
    assert!(started.elapsed() < Duration::from_secs(1));
    running.stop().await;
}

#[tokio::test]
async fn a_hold_ends_when_the_remote_is_gone_or_in_standby() {
    let (tv, running, mut remote) = shield().await;
    let id = running.remote_id();
    // A second Remote keeps the TV in use.
    let mut other = running.remote().await;
    subscribe(&mut other, &[&id]).await;
    assert_eq!(
        command(&mut remote, &id, "send_cmd", held("CURSOR_ENTER")).await,
        200
    );
    remote.close().await;
    assert_eq!(keys(&tv, 2).await, [(CENTER, START), (CENTER, END)]);

    assert_eq!(
        command(&mut other, &id, "send_cmd", held("CURSOR_ENTER")).await,
        200
    );
    other.send_event("enter_standby", None).await.expect("sent");
    let received = keys(&tv, 4).await;
    assert_eq!(received[2..], [(CENTER, START), (CENTER, END)]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(tv.record().keys.len(), 4, "one end each");
    running.stop().await;
}

#[tokio::test]
async fn a_media_player_command_during_a_hold_follows_its_end() {
    let (tv, running, mut remote) = shield().await;
    let id = running.remote_id();
    assert_eq!(
        command(&mut remote, &id, "send_cmd", held("VOLUME_DOWN")).await,
        200
    );
    let up = message("media_player", &running.id, "cursor_up", None);
    let response = remote
        .request("entity_command", Some(up))
        .await
        .expect("a response");
    assert_eq!(response["code"], 200);
    assert_eq!(
        keys(&tv, 3).await,
        [(VOLUME_DOWN, START), (VOLUME_DOWN, END), (UP, SHORT)]
    );
    running.stop().await;
}

#[tokio::test]
async fn a_held_long_variant_is_one_long_press_of_the_duration() {
    let (tv, running, mut remote) = shield().await;
    let id = running.remote_id();
    let seen = arrivals(&tv, Duration::from_millis(1500));
    let hold = async {
        for n in 0..6 {
            if n > 0 {
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
            assert_eq!(
                command(&mut remote, &id, "send_cmd", held("HOME_LONG")).await,
                200
            );
        }
        assert_eq!(command(&mut remote, &id, "stop_send", None).await, 200);
    };
    let (seen, ()) = tokio::join!(seen, hold);
    let [((HOME, START), start), ((HOME, END), end)] = seen[..] else {
        panic!("{seen:?}");
    };
    let held = end - start;
    assert!(
        held >= Duration::from_millis(800) - SLACK && held <= Duration::from_millis(800) + SLACK,
        "held {held:?}"
    );
    running.stop().await;
}

#[tokio::test]
async fn a_tv_that_cannot_be_reached_answers_503_and_its_release_sends_nothing() {
    // Nothing listens on these ports.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = closed.local_addr().expect("an address").port();
    drop(closed);
    let mut record = Tv::new("0A1B2C3D4E09");
    record.set_address("127.0.0.1");
    record.set_identity(Some(identity()));
    let running = Running::with(record, port, port).await;
    let id = running.remote_id();
    let mut remote = running.remote().await;
    available(&mut remote, &id).await;
    subscribe(&mut remote, &[&id]).await;
    let up = Some(json!({ "command": "CURSOR_UP" }));
    assert_eq!(command(&mut remote, &id, "send_cmd", up).await, 503);
    assert_eq!(
        command(&mut remote, &id, "send_cmd", held("CURSOR_UP")).await,
        503
    );
    assert_eq!(command(&mut remote, &id, "stop_send", None).await, 200);
    running.stop().await;
}

#[tokio::test]
async fn a_tv_that_needs_pairing_answers_409() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    tv.reject(Some(Rejection::CertificateUnknown));
    let running = Running::start(&tv).await;
    let id = running.remote_id();
    let mut remote = running.remote().await;
    available(&mut remote, &id).await;
    subscribe(&mut remote, &[&id]).await;
    for _ in 0..250 {
        if running
            .store
            .get(&running.id)
            .is_some_and(|tv| tv.needs_pairing())
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let up = Some(json!({ "command": "CURSOR_UP" }));
    assert_eq!(command(&mut remote, &id, "send_cmd", up).await, 409);
    running.stop().await;
}

#[tokio::test]
async fn the_state_follows_the_media_player() {
    let (tv, running, mut remote) = shield().await;
    let id = running.remote_id();
    let player = running.id.clone();
    subscribe(&mut remote, &[&player]).await;
    tv.set_app("com.netflix.ninja");
    wait_state(&mut remote, &player, "PLAYING").await;
    assert_eq!(state(&mut remote, &id).await, "ON");
    tv.set_power(false);
    wait_state(&mut remote, &id, "OFF").await;
    tv.set_power(true);
    wait_state(&mut remote, &id, "ON").await;
    // The screensaver: the media player is STANDBY, the remote entity stays ON.
    tv.set_app("com.google.android.backdrop");
    wait_state(&mut remote, &player, "STANDBY").await;
    tokio::time::sleep(SILENCE).await;
    assert_eq!(state(&mut remote, &id).await, "ON");
    // The TV goes away: both are unavailable.
    drop(tv);
    wait_state(&mut remote, &player, "UNAVAILABLE").await;
    wait_state(&mut remote, &id, "UNAVAILABLE").await;
    running.stop().await;
}
