//! The media-player entity of a TV with the SDK's test client `RemoteSimulator` and the simulated TV over TLS
//! (design D2, D8 to D11 of the change media-player): the entity a Remote gets, the state that
//! follows the TV, and the commands with their results and what reaches the TV.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::path::Path;
use std::time::{Duration, Instant};

use androidtv_remote::keycode::Direction;
use androidtv_remote::session::Volume;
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

/// A driver with the shipped profiles and app tables, following a store with one TV.
struct Running {
    driver: Driver,
    store: TvStore,
    devices: Devices,
    id: String,
    _dir: TestDir,
}

impl Running {
    /// The driver for the simulated TV, stored with this manufacturer and model.
    async fn start(tv: &SimulatedTv, manufacturer: &str, model: &str) -> Self {
        let mut record = Tv::new(tv.device_id());
        record.set_name("Living room");
        record.set_address(tv.address());
        record.set_identity(Some(identity()));
        record.set_manufacturer(manufacturer);
        record.set_model(model);
        let (remote_port, pairing_port) = (tv.remote_port(), tv.pairing_port());
        Self::with(record, remote_port, pairing_port).await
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

/// The media player of `id` in the available entities, once it is there.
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
    panic!("no media player {id}");
}

/// The attributes of the media player now, as a JSON object; `null` when the Remote does not
/// subscribe to it.
async fn attributes(remote: &mut RemoteSimulator, id: &str) -> Value {
    let response = remote
        .request("get_entity_states", None)
        .await
        .expect("states");
    response["msg_data"]
        .as_array()
        .expect("a list")
        .iter()
        .find(|entity| entity["entity_id"] == id)
        .map(|entity| entity["attributes"].clone())
        .unwrap_or_default()
}

/// Subscribes to the media player: the TV is used and connected.
async fn subscribe(remote: &mut RemoteSimulator, id: &str) {
    let response = remote
        .request("subscribe_events", Some(json!({ "entity_ids": [id] })))
        .await
        .expect("subscribed");
    assert_eq!(response["code"], 200, "{response}");
}

/// The attributes of the `entity_change` events until the driver is silent.
async fn changes(remote: &mut RemoteSimulator) -> Vec<Value> {
    let mut changes = Vec::new();
    while let Ok(message) = tokio::time::timeout(SILENCE, remote.next_message()).await {
        let message = message.expect("a message");
        if message["msg"] == "entity_change" {
            changes.push(message["msg_data"]["attributes"].clone());
        }
    }
    changes
}

/// Waits until the attributes of the media player satisfy `condition`.
async fn wait_attributes(
    remote: &mut RemoteSimulator,
    id: &str,
    condition: impl Fn(&Value) -> bool,
) -> Value {
    for _ in 0..250 {
        let now = attributes(remote, id).await;
        if condition(&now) {
            return now;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("attributes: {:?}", attributes(remote, id).await);
}

/// Sends a command to the media player; the status of the response.
async fn command(remote: &mut RemoteSimulator, id: &str, cmd: &str, params: Option<Value>) -> i64 {
    let mut data = json!({ "entity_type": "media_player", "entity_id": id, "cmd_id": cmd });
    if let Some(params) = params {
        data["params"] = params;
    }
    let response = remote
        .request("entity_command", Some(data))
        .await
        .expect("a response");
    response["code"].as_i64().unwrap_or_default()
}

/// The keys the TV received, as `(code, direction)`, once there are `count`; a little later, so
/// that one more would be seen too.
async fn keys(tv: &SimulatedTv, count: usize) -> Vec<(i32, i32)> {
    tokio::time::timeout(SOON, tv.wait_for(|r| r.keys.len() >= count))
        .await
        .unwrap_or_else(|_| panic!("{count} keys: {:?}", tv.record().keys));
    tokio::time::sleep(Duration::from_millis(50)).await;
    tv.record()
        .keys
        .iter()
        .map(|press| (press.key_code, press.direction))
        .collect()
}

const SHORT: i32 = Direction::Short as i32;
const START: i32 = Direction::StartLong as i32;
const END: i32 = Direction::EndLong as i32;

/// A simulated Chromecast and its driver, used by a Remote and connected.
async fn chromecast() -> (SimulatedTv, Running, RemoteSimulator) {
    let tv = SimulatedTv::start(TvConfig {
        manufacturer: "Google".to_owned(),
        model: "Chromecast HD".to_owned(),
        ..TvConfig::default()
    })
    .await;
    let running = Running::start(&tv, "Google", "Chromecast HD").await;
    let mut remote = running.remote().await;
    available(&mut remote, &running.id).await;
    subscribe(&mut remote, &running.id).await;
    tokio::time::timeout(SOON, tv.wait_for(|r| r.open == 1))
        .await
        .expect("connected");
    let id = running.id.clone();
    wait_attributes(&mut remote, &id, |a| a["state"] == "ON").await;
    changes(&mut remote).await;
    (tv, running, remote)
}

#[tokio::test]
async fn the_remote_gets_the_media_player_of_the_tv_with_its_profile() {
    let tv = SimulatedTv::start(TvConfig {
        manufacturer: "Google".to_owned(),
        model: "Chromecast HD".to_owned(),
        ..TvConfig::default()
    })
    .await;
    let running = Running::start(&tv, "Google", "Chromecast HD").await;
    let id = running.id.clone();
    let mut remote = running.remote().await;
    let entity = available(&mut remote, &id).await;
    assert_eq!(entity["entity_type"], "media_player");
    assert_eq!(entity["name"]["en"], "Living room");
    assert_eq!(entity["device_class"], "tv");
    // The Chromecast profile's features, without `search`, which the API does not have, and
    // `media_image_url`, which every entity has (design Implementation notes of app-metadata).
    assert_eq!(
        entity["features"],
        json!([
            "on_off",
            "toggle",
            "volume_up_down",
            "mute_toggle",
            "play_pause",
            "stop",
            "next",
            "previous",
            "home",
            "menu",
            "context_menu",
            "channel_switcher",
            "dpad",
            "numpad",
            "select_source",
            "media_title",
            "fast_forward",
            "rewind",
            "settings",
            "media_image_url"
        ])
    );
    assert_eq!(entity["options"]["simple_commands"], json!(["SCREENSAVER"]));

    assert_eq!(tv.record().sessions, 0, "not used, not connected");
    running.stop().await;
}

#[tokio::test]
async fn the_first_subscription_after_a_start_is_unknown_with_the_source_list() {
    // A TV that takes the connection and never answers: the driver stays connecting.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = silent.local_addr().expect("an address").port();
    let mut record = Tv::new("0A1B2C3D4E08");
    record.set_address("127.0.0.1");
    record.set_identity(Some(identity()));
    let running = Running::with(record, port, port).await;
    let id = running.id.clone();
    let mut remote = running.remote().await;
    available(&mut remote, &id).await;
    subscribe(&mut remote, &id).await;
    let before = attributes(&mut remote, &id).await;
    assert_eq!(before["state"], "UNKNOWN", "{before}");
    let sources = before["source_list"].as_array().expect("a source list");
    assert_eq!(
        sources[..4],
        [
            json!("YouTube"),
            json!("Prime Video"),
            json!("Plex"),
            json!("Netflix")
        ]
    );
    assert!(before["media_title"].is_null(), "{before}");
    // A command while the TV connects is answered at once.
    assert_eq!(command(&mut remote, &id, "cursor_up", None).await, 503);
    running.stop().await;
    drop(silent);
}

#[tokio::test]
async fn the_state_follows_the_tv() {
    let (tv, running, mut remote) = chromecast().await;
    let id = running.id.clone();

    tv.set_app("com.google.android.apps.tv.launcherx");
    let home = wait_attributes(&mut remote, &id, |a| a["source"] == "Android TV").await;
    assert_eq!(home["state"], "ON");

    tv.set_app("com.netflix.ninja");
    let netflix = wait_attributes(&mut remote, &id, |a| a["state"] == "PLAYING").await;
    assert_eq!(netflix["source"], "Netflix");
    assert_eq!(netflix["media_title"], "Netflix");
    changes(&mut remote).await;
    // The same app again: nothing is sent.
    tv.set_app("com.netflix.ninja");
    assert!(changes(&mut remote).await.is_empty());

    tv.set_app("com.google.android.backdrop");
    let screensaver = wait_attributes(&mut remote, &id, |a| a["state"] == "STANDBY").await;
    assert!(screensaver["media_title"].is_null(), "{screensaver}");

    tv.set_volume(Volume {
        level: Some(10),
        max: Some(25),
        muted: Some(true),
        ..Volume::default()
    });
    let volume = wait_attributes(&mut remote, &id, |a| a["volume"] == 40).await;
    assert_eq!(volume["muted"], true);

    tv.set_power(false);
    wait_attributes(&mut remote, &id, |a| a["state"] == "OFF").await;

    // The Remote's standby closes the connection; the state stays.
    remote
        .send_event("enter_standby", None)
        .await
        .expect("sent");
    tokio::time::timeout(SOON, tv.wait_for(|r| r.open == 0))
        .await
        .expect("closed");
    assert_eq!(attributes(&mut remote, &id).await["state"], "OFF");
    remote.send_event("exit_standby", None).await.expect("sent");
    tokio::time::timeout(SOON, tv.wait_for(|r| r.open == 1))
        .await
        .expect("connected again");
    tokio::time::sleep(SILENCE).await;
    assert_eq!(attributes(&mut remote, &id).await["state"], "OFF");
    running.stop().await;
}

#[tokio::test]
async fn keys_and_their_actions_reach_the_tv() {
    let (tv, running, mut remote) = chromecast().await;
    let id = running.id.clone();

    assert_eq!(command(&mut remote, &id, "cursor_up", None).await, 200);
    assert_eq!(keys(&tv, 1).await, [(19, SHORT)]);

    // The Chromecast profile maps the context menu to a long press of the centre key.
    let started = Instant::now();
    assert_eq!(command(&mut remote, &id, "context_menu", None).await, 200);
    assert!(
        started.elapsed() >= Duration::from_millis(800),
        "answered after the end"
    );
    assert_eq!(keys(&tv, 3).await[1..], [(23, START), (23, END)]);

    // The built-in mapping ignores case.
    assert_eq!(command(&mut remote, &id, "PLAY_PAUSE", None).await, 200);
    assert_eq!(keys(&tv, 4).await[3..], [(85, SHORT)]);

    // A simple command of the profile: a double click of back.
    assert_eq!(command(&mut remote, &id, "SCREENSAVER", None).await, 200);
    assert_eq!(keys(&tv, 6).await[4..], [(4, SHORT), (4, SHORT)]);

    assert_eq!(command(&mut remote, &id, "make_coffee", None).await, 400);
    assert_eq!(keys(&tv, 6).await.len(), 6, "nothing sent");
    running.stop().await;
}

#[tokio::test]
async fn power_only_when_needed_and_toggle_always() {
    let (tv, running, mut remote) = chromecast().await;
    let id = running.id.clone();
    // The TV is on.
    assert_eq!(command(&mut remote, &id, "on", None).await, 200);
    assert!(keys(&tv, 0).await.is_empty(), "on while on sends nothing");
    assert_eq!(command(&mut remote, &id, "off", None).await, 200);
    assert_eq!(keys(&tv, 1).await, [(26, SHORT)]);
    assert_eq!(command(&mut remote, &id, "toggle", None).await, 200);
    assert_eq!(keys(&tv, 2).await, [(26, SHORT), (26, SHORT)]);

    tv.set_power(false);
    wait_attributes(&mut remote, &id, |a| a["state"] == "OFF").await;
    assert_eq!(command(&mut remote, &id, "off", None).await, 200);
    assert_eq!(keys(&tv, 2).await.len(), 2, "off while off sends nothing");
    assert_eq!(command(&mut remote, &id, "on", None).await, 200);
    assert_eq!(keys(&tv, 3).await[2..], [(26, SHORT)]);

    assert_eq!(command(&mut remote, &id, "volume_up", None).await, 200);
    assert_eq!(keys(&tv, 4).await[3..], [(24, SHORT)]);
    // Setting a volume needs Google Cast.
    let volume = Some(json!({ "volume": 30 }));
    assert_eq!(command(&mut remote, &id, "volume", volume).await, 503);
    assert_eq!(keys(&tv, 4).await.len(), 4);
    running.stop().await;
}

#[tokio::test]
async fn sources_open_their_link_or_press_the_input_key() {
    let (tv, running, mut remote) = chromecast().await;
    let id = running.id.clone();
    let select = |source: &str| Some(json!({ "source": source }));

    assert_eq!(
        command(&mut remote, &id, "select_source", select("Netflix")).await,
        200
    );
    assert_eq!(
        command(&mut remote, &id, "select_source", select("HDMI 2")).await,
        200
    );
    let package = select("org.jellyfin.androidtv");
    assert_eq!(
        command(&mut remote, &id, "select_source", package).await,
        200
    );
    let record = tokio::time::timeout(SOON, tv.wait_for(|r| r.app_links.len() == 2))
        .await
        .expect("the links");
    assert_eq!(
        record.app_links,
        ["netflix://", "market://launch?id=org.jellyfin.androidtv"]
    );
    assert_eq!(keys(&tv, 1).await, [(244, SHORT)]);

    assert_eq!(command(&mut remote, &id, "select_source", None).await, 400);
    running.stop().await;
}

#[tokio::test]
async fn a_rename_redefines_the_entity() {
    let (_tv, running, mut remote) = chromecast().await;
    let id = running.id.clone();
    running
        .store
        .devices()
        .update(&id, |tv| tv.set_name("Kitchen"))
        .await
        .expect("stored");
    for _ in 0..100 {
        if available(&mut remote, &id).await["name"]["en"] == "Kitchen" {
            running.stop().await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("not renamed: {}", available(&mut remote, &id).await);
}

#[tokio::test]
async fn a_tv_that_cannot_be_reached_answers_503() {
    // Nothing listens on these ports.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = closed.local_addr().expect("an address").port();
    drop(closed);
    let mut record = Tv::new("0A1B2C3D4E09");
    record.set_address("127.0.0.1");
    record.set_identity(Some(identity()));
    let running = Running::with(record, port, port).await;
    let id = running.id.clone();
    let mut remote = running.remote().await;
    available(&mut remote, &id).await;
    subscribe(&mut remote, &id).await;
    assert_eq!(command(&mut remote, &id, "cursor_up", None).await, 503);
    // `on` has nothing to send for a TV last seen on, but needs the connection all the same.
    assert_eq!(command(&mut remote, &id, "on", None).await, 503);
    running.stop().await;
}

#[tokio::test]
async fn a_tv_that_needs_pairing_answers_409() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    tv.reject(Some(Rejection::CertificateUnknown));
    let running = Running::start(&tv, "Acme", "Fake TV").await;
    let id = running.id.clone();
    let mut remote = running.remote().await;
    available(&mut remote, &id).await;
    subscribe(&mut remote, &id).await;
    for _ in 0..250 {
        if running.store.get(&id).is_some_and(|tv| tv.needs_pairing()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(command(&mut remote, &id, "cursor_up", None).await, 409);
    running.stop().await;
}
