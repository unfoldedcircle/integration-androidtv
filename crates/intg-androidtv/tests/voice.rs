//! The voice-assistant entity of a TV with the SDK's test client and the simulated TV over TLS
//! (`voice-assistant`; tasks 6.1 and 6.2 of the change voice-assistant, task 5.2 of the change
//! voice-by-support): the entity a Remote gets, its state, and the course of a voice session from
//! `voice_start` to its end, with what reaches the TV.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::path::Path;
use std::time::{Duration, Instant};

use fake_tv::{SimulatedTv, TV_FEATURES, TvConfig};
use intg_androidtv::apps::Apps;
use intg_androidtv::device::network::{Network, TvNetwork};
use intg_androidtv::device::registry::Devices;
use intg_androidtv::entities::MediaPlayers;
use intg_androidtv::profiles::{self, Profiles};
use intg_androidtv::store::{Tv, TvStore};
use serde_json::{Value, json};
use support::TestDir;
use support::devices::{Driver, SILENCE, Slow, WAKE_UP, identity};
use ucr_integration_testing::TestRemote;

/// How long a test waits for something that happens soon.
const SOON: Duration = Duration::from_secs(5);

/// The search key, after which the TV asks for a voice session.
const SEARCH: i32 = 84;

/// The feature bits of the protocol for voice and push-to-talk.
const VOICE: i32 = 1 << 3;
const PUSH_TO_TALK: i32 = 1 << 4;

/// A driver with the shipped app tables, following a store with one TV.
struct Running {
    driver: Driver,
    store: TvStore,
    devices: Devices,
    /// The identifier of the TV.
    id: String,
    _dir: TestDir,
}

/// The stored record of the simulated TV, stored as supporting voice and as offering push-to-talk
/// or not.
fn record(tv: &SimulatedTv, push_to_talk: bool) -> Tv {
    let mut record = Tv::new(tv.device_id());
    record.set_name("Living room");
    record.set_address(tv.address());
    record.set_identity(Some(identity()));
    record.set_manufacturer("Acme");
    record.set_model("Fake TV");
    record.set_supports_push_to_talk(push_to_talk);
    record.set_supports_voice(true);
    record
}

impl Running {
    /// The driver for the simulated TV with voice, stored with push-to-talk support or not.
    async fn start(tv: &SimulatedTv, push_to_talk: bool) -> Self {
        Self::with(record(tv, push_to_talk), tv, Profiles::built_in()).await
    }

    async fn with(record: Tv, tv: &SimulatedTv, profiles: Profiles) -> Self {
        let ports = (tv.remote_port(), tv.pairing_port());
        Self::on(record, profiles, |driver| network(driver, ports)).await
    }

    /// The driver for the TV of `record`, on the network made for the driver.
    async fn on<N: Network + Clone>(
        record: Tv,
        profiles: Profiles,
        network: impl FnOnce(&Driver) -> N,
    ) -> Self {
        let dir = TestDir::new();
        let (store, _) = TvStore::open(dir.path()).await.expect("a store");
        let id = record.id().to_owned();
        store.devices().replace(vec![record]).await.expect("stored");
        let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
        let hooks = MediaPlayers::new(profiles, Apps::load(&config));
        let driver = Driver::start().await;
        let network = network(&driver);
        let devices = Devices::start(driver.handle.clone(), store.clone(), hooks, network);
        Self {
            driver,
            store,
            devices,
            id,
            _dir: dir,
        }
    }

    /// The identifier of the voice-assistant entity.
    fn voice_id(&self) -> String {
        format!("voice_assistant.{}", self.id)
    }

    /// A Remote that uses the TV: it subscribes to the voice entity and the media player.
    async fn remote(&self) -> TestRemote {
        let mut remote = connect(self).await;
        let ids = [self.voice_id(), self.id.clone()];
        let response = remote
            .request("subscribe_events", Some(json!({ "entity_ids": ids })))
            .await
            .expect("subscribed");
        assert_eq!(response["code"], 200, "{response}");
        remote
    }

    /// Sends `voice_start` for the session; the status of the response.
    async fn start_session(&self, remote: &mut TestRemote, session: u32, params: Value) -> i64 {
        let mut params = params;
        params["session_id"] = json!(session);
        let data = json!({
            "entity_type": "voice_assistant",
            "entity_id": self.voice_id(),
            "cmd_id": "voice_start",
            "params": params
        });
        let response = remote
            .request("entity_command", Some(data))
            .await
            .expect("a response");
        response["code"].as_i64().unwrap_or_default()
    }

    async fn stop(self) {
        self.devices.stop().await;
        self.driver.stop().await;
    }
}

/// The production network with the ports `(remote, pairing)`.
fn network(driver: &Driver, (remote, pairing): (u16, u16)) -> TvNetwork {
    TvNetwork::new(driver.handle.discovery()).with_ports(remote, pairing)
}

/// The data of the next `assistant_event`, at most `limit`.
async fn event_within(remote: &mut TestRemote, limit: Duration) -> Value {
    let event = tokio::time::timeout(limit, remote.expect_event("assistant_event"))
        .await
        .expect("an assistant event in time")
        .expect("an assistant event");
    event["msg_data"].clone()
}

async fn event(remote: &mut TestRemote) -> Value {
    event_within(remote, SOON).await
}

/// The type of an event, with the code of an error.
fn kind(event: &Value) -> String {
    match event["type"].as_str() {
        Some("error") => format!("error {}", event["data"]["code"].as_str().unwrap_or("")),
        Some(other) => other.to_owned(),
        None => format!("{event}"),
    }
}

/// The entity `id` in the available entities; `null` when it is not there.
async fn available(remote: &mut TestRemote, id: &str) -> Value {
    let response = remote
        .request("get_available_entities", None)
        .await
        .expect("entities");
    response["msg_data"]["available_entities"]
        .as_array()
        .expect("a list")
        .iter()
        .find(|entity| entity["entity_id"] == id)
        .cloned()
        .unwrap_or(Value::Null)
}

/// The state of an entity now.
async fn state(remote: &mut TestRemote, id: &str) -> Value {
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
async fn wait_state(remote: &mut TestRemote, id: &str, expected: &str) {
    for _ in 0..250 {
        if state(remote, id).await == expected {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("{id}: {}", state(remote, id).await);
}

/// Waits until the record of the simulated TV satisfies `condition`.
async fn wait_tv(
    tv: &SimulatedTv,
    condition: impl FnMut(&fake_tv::Record) -> bool,
) -> fake_tv::Record {
    tokio::time::timeout(SOON, tv.wait_for(condition))
        .await
        .unwrap_or_else(|_| panic!("the TV in time: {:?}", tv.record()))
}

/// The keys the TV received, by their code.
fn keys(tv: &SimulatedTv) -> Vec<i32> {
    tv.record()
        .keys
        .iter()
        .map(|press| press.key_code)
        .collect()
}

/// Audio of `len` bytes whose bytes count up from `from`.
fn audio(from: u8, len: usize) -> Vec<u8> {
    (0..len).map(|n| from.wrapping_add(n as u8)).collect()
}

/// A TV with voice and push-to-talk that starts push-to-talk.
fn full() -> TvConfig {
    TvConfig::default()
}

/// A TV without voice.
fn no_voice() -> TvConfig {
    TvConfig {
        features: TV_FEATURES & !VOICE & !PUSH_TO_TALK,
        ..TvConfig::default()
    }
}

/// A TV with voice and without push-to-talk.
fn key_only() -> TvConfig {
    TvConfig {
        features: TV_FEATURES & !PUSH_TO_TALK,
        ..TvConfig::default()
    }
}

/// A test client that waits longer than the 1.5 s of a start without a connection.
async fn connect(running: &Running) -> TestRemote {
    TestRemote::builder(running.driver.addr)
        .timeout(Duration::from_secs(10))
        .connect()
        .await
        .expect("connect")
}

// 6.1: the entity.

#[tokio::test]
async fn the_entity_has_the_audio_and_the_profiles_of_the_tv() {
    let tv = SimulatedTv::start(full()).await;
    let running = Running::start(&tv, true).await;
    let mut remote = TestRemote::connect(running.driver.addr)
        .await
        .expect("connect");
    let entity = available(&mut remote, &running.voice_id()).await;
    assert_eq!(entity["entity_type"], "voice_assistant", "{entity}");
    assert_eq!(
        entity["name"]["en"], "Living room Voice Command",
        "{entity}"
    );
    assert_eq!(
        entity["name"]["de_DE"], "Living room Sprachbefehl",
        "{entity}"
    );
    assert_eq!(entity["features"], json!([]));
    assert_eq!(
        entity["options"]["audio_cfg"],
        json!({ "channels": 1, "sample_rate": 16000, "sample_format": "I16" })
    );
    assert_eq!(
        entity["options"]["profiles"],
        json!([
            { "id": "ptt", "name": "Push-to-talk" },
            { "id": "search", "name": "Voice search" }
        ])
    );
    assert_eq!(entity["options"]["preferred_profile"], "ptt");

    // The stored support changes: the entity is redefined.
    let mut changed = running.store.get(&running.id).expect("stored");
    changed.set_supports_push_to_talk(false);
    running
        .store
        .devices()
        .replace(vec![changed.clone()])
        .await
        .expect("stored");
    let mut after = Value::Null;
    for _ in 0..250 {
        after = available(&mut remote, &running.voice_id()).await;
        if after["options"]["preferred_profile"] == "search" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        after["options"]["profiles"],
        json!([{ "id": "search", "name": "Voice search" }]),
        "{after}"
    );

    // Stored as not supporting voice, as by the reading after a pairing: no entity.
    changed.set_supports_voice(false);
    running
        .store
        .devices()
        .replace(vec![changed])
        .await
        .expect("stored");
    for _ in 0..250 {
        if available(&mut remote, &running.voice_id()).await.is_null() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(available(&mut remote, &running.voice_id()).await.is_null());
    running.stop().await;
}

#[tokio::test]
async fn a_tv_without_voice_has_no_entity() {
    let tv = SimulatedTv::start(no_voice()).await;
    let mut stored = record(&tv, false);
    stored.set_supports_voice(false);
    let running = Running::with(stored, &tv, Profiles::built_in()).await;
    let mut remote = TestRemote::connect(running.driver.addr)
        .await
        .expect("connect");
    assert_eq!(
        available(&mut remote, &running.id).await["entity_type"],
        "media_player"
    );
    assert!(available(&mut remote, &running.voice_id()).await.is_null());
    running.stop().await;
}

#[tokio::test]
async fn the_state_follows_the_media_player() {
    let tv = SimulatedTv::start(key_only()).await;
    let running = Running::start(&tv, false).await;
    let mut remote = running.remote().await;
    let voice = running.voice_id();
    wait_state(&mut remote, &voice, "ON").await;
    tv.set_power(false);
    wait_state(&mut remote, &voice, "OFF").await;
    tv.set_power(true);
    wait_state(&mut remote, &voice, "ON").await;
    // The TV goes away.
    drop(tv);
    wait_state(&mut remote, &voice, "UNAVAILABLE").await;
    running.stop().await;
}

// 6.2: the sessions.

#[tokio::test]
async fn a_session_with_the_search_key() {
    let tv = SimulatedTv::start(full()).await;
    let running = Running::start(&tv, true).await;
    let mut remote = running.remote().await;
    let code = running
        .start_session(&mut remote, 8, json!({ "profile_id": "search" }))
        .await;
    assert_eq!(code, 200);
    let ready = event(&mut remote).await;
    assert_eq!(kind(&ready), "ready");
    assert_eq!(ready["session_id"], 8);
    // Ready only after the TV asked for the session.
    let record = tv.record();
    assert_eq!(record.voice_requests.len(), 1, "{record:?}");
    assert_eq!(keys(&tv), [SEARCH]);

    remote.voice_begin(8, 1, 16000, "I16").await.expect("sent");
    let sent: Vec<u8> = [audio(0, 320), audio(100, 320), audio(200, 320)].concat();
    for chunk in sent.chunks(320) {
        remote.voice_data(8, chunk).await.expect("sent");
    }
    remote.voice_end(8).await.expect("sent");
    assert_eq!(kind(&event(&mut remote).await), "finished");
    let record = wait_tv(&tv, |r| !r.voice_ends.is_empty()).await;
    let session = record.voice_requests[0];
    assert_eq!(record.voice_begins.len(), 1);
    assert_eq!(record.voice_begins[0].session_id, session);
    assert_eq!(record.voice_begins[0].sample_rate, 16000);
    assert_eq!(record.voice_audio, sent);
    assert_eq!(record.voice_chunks, [200, 200, 200, 200, 160]);
    assert_eq!(record.voice_ends, [session]);
    running.stop().await;
}

#[tokio::test]
async fn a_session_without_a_profile_uses_push_to_talk_where_offered() {
    let tv = SimulatedTv::start(full()).await;
    let running = Running::start(&tv, true).await;
    let mut remote = running.remote().await;
    // The connection is ready before the start, so that nothing reaches the TV before the audio.
    wait_tv(&tv, |r| r.open == 1).await;
    assert_eq!(running.start_session(&mut remote, 8, json!({})).await, 200);
    assert_eq!(kind(&event(&mut remote).await), "ready");
    // Ready at once: nothing at the TV yet.
    let record = tv.record();
    assert!(record.voice_begins.is_empty(), "{record:?}");
    remote.voice_begin(8, 1, 16000, "I16").await.expect("sent");
    remote.voice_data(8, &audio(0, 400)).await.expect("sent");
    remote.voice_end(8).await.expect("sent");
    assert_eq!(kind(&event(&mut remote).await), "finished");
    let record = wait_tv(&tv, |r| !r.voice_ends.is_empty()).await;
    assert_eq!(record.voice_begins[0].session_id, -1);
    assert_eq!(record.voice_begins[0].sample_rate, 16000);
    assert_eq!(record.voice_audio, audio(0, 400));
    assert_eq!(record.voice_ends, [-1]);
    assert!(keys(&tv).is_empty(), "no key");
    assert!(record.voice_requests.is_empty());
    running.stop().await;
}

#[tokio::test]
async fn a_tap_without_audio_sends_nothing_to_the_tv() {
    let tv = SimulatedTv::start(full()).await;
    let running = Running::start(&tv, true).await;
    let mut remote = running.remote().await;
    assert_eq!(
        running
            .start_session(&mut remote, 8, json!({ "profile_id": "ptt" }))
            .await,
        200
    );
    assert_eq!(kind(&event(&mut remote).await), "ready");
    remote.voice_end(8).await.expect("sent");
    assert_eq!(kind(&event(&mut remote).await), "finished");
    tokio::time::sleep(SILENCE).await;
    let record = tv.record();
    assert!(record.voice_begins.is_empty(), "{record:?}");
    assert!(record.voice_ends.is_empty(), "{record:?}");
    assert!(keys(&tv).is_empty());
    running.stop().await;
}

#[tokio::test]
async fn an_unknown_profile_uses_the_preferred_one() {
    let tv = SimulatedTv::start(key_only()).await;
    let running = Running::start(&tv, false).await;
    let mut remote = running.remote().await;
    // Push-to-talk is not offered: "ptt" is as unknown as any other id.
    for (session, profile) in [(8, "assistant"), (9, "ptt")] {
        let code = running
            .start_session(&mut remote, session, json!({ "profile_id": profile }))
            .await;
        assert_eq!(code, 200);
        assert_eq!(kind(&event(&mut remote).await), "ready");
        remote.voice_end(session).await.expect("sent");
        assert_eq!(kind(&event(&mut remote).await), "finished");
    }
    // The search key both times.
    assert_eq!(keys(&tv), [SEARCH, SEARCH]);
    assert!(tv.record().voice_begins.iter().all(|b| b.session_id > 0));
    running.stop().await;
}

#[tokio::test]
async fn push_to_talk_without_the_grant_uses_the_search_key() {
    // Stored as offering push-to-talk, but the TV no longer does.
    let tv = SimulatedTv::start(TvConfig {
        features: TV_FEATURES & !PUSH_TO_TALK,
        ..full()
    })
    .await;
    let running = Running::start(&tv, true).await;
    let mut remote = running.remote().await;
    wait_tv(&tv, |r| r.open == 1).await;
    let code = running
        .start_session(&mut remote, 8, json!({ "profile_id": "ptt" }))
        .await;
    assert_eq!(code, 200);
    assert_eq!(kind(&event(&mut remote).await), "ready");
    remote.voice_end(8).await.expect("sent");
    assert_eq!(kind(&event(&mut remote).await), "finished");
    assert_eq!(keys(&tv), [SEARCH]);
    running.stop().await;
}

#[tokio::test]
async fn audio_in_another_format_is_refused() {
    let tv = SimulatedTv::start(full()).await;
    let running = Running::start(&tv, true).await;
    let mut remote = running.remote().await;
    let formats = [
        json!({ "channels": 1, "sample_rate": 8000, "sample_format": "I16" }),
        json!({ "channels": 2, "sample_rate": 16000, "sample_format": "I16" }),
    ];
    for (session, format) in (8..).zip(formats) {
        let code = running
            .start_session(&mut remote, session, json!({ "audio_cfg": format }))
            .await;
        assert_eq!(code, 200);
        assert_eq!(kind(&event(&mut remote).await), "error INVALID_AUDIO");
    }
    tokio::time::sleep(SILENCE).await;
    let record = tv.record();
    assert!(keys(&tv).is_empty());
    assert!(record.voice_begins.is_empty(), "{record:?}");
    running.stop().await;
}

#[tokio::test]
async fn a_tv_that_does_not_ask_ends_the_session_with_a_timeout_after_2_s() {
    let tv = SimulatedTv::start(TvConfig {
        voice_keys: Vec::new(),
        ..key_only()
    })
    .await;
    let running = Running::start(&tv, false).await;
    let mut remote = running.remote().await;
    wait_tv(&tv, |r| r.open == 1).await;
    let started = Instant::now();
    assert_eq!(running.start_session(&mut remote, 8, json!({})).await, 200);
    let end = event(&mut remote).await;
    let waited = started.elapsed();
    assert_eq!(kind(&end), "error TIMEOUT");
    assert!(
        waited >= Duration::from_millis(1900) && waited < Duration::from_millis(3500),
        "{waited:?}"
    );
    assert_eq!(keys(&tv), [SEARCH]);
    assert!(tv.record().voice_begins.is_empty());
    running.stop().await;
}

#[tokio::test]
/// A TV stored as supporting voice that no longer offers it keeps its entity: a connection never
/// removes the support (design D1, D5 of the change voice-by-support).
async fn a_tv_that_does_not_grant_voice_is_unavailable_at_once() {
    let tv = SimulatedTv::start(no_voice()).await;
    let running = Running::start(&tv, false).await;
    let mut remote = running.remote().await;
    wait_tv(&tv, |r| r.open == 1).await;
    // The connection is ready when the TV reported its state.
    wait_state(&mut remote, &running.voice_id(), "ON").await;
    let started = Instant::now();
    assert_eq!(running.start_session(&mut remote, 8, json!({})).await, 200);
    assert_eq!(kind(&event(&mut remote).await), "error SERVICE_UNAVAILABLE");
    assert!(started.elapsed() < Duration::from_secs(1));
    tokio::time::sleep(SILENCE).await;
    assert!(keys(&tv).is_empty());
    assert!(
        running
            .store
            .get(&running.id)
            .expect("stored")
            .supports_voice()
    );
    assert!(!available(&mut remote, &running.voice_id()).await.is_null());
    assert_eq!(tv.record().sessions, 1, "not connected again");
    running.stop().await;
}

/// Spec `voice-assistant` "Voice reported at a connection": a TV stored as not supporting voice
/// whose connection reports voice gets its entity without a restart and without a setup, and is
/// connected once more, asking for voice (design D1, D2 of the change voice-by-support).
#[tokio::test]
async fn voice_reported_at_a_connection_adds_the_entity_and_connects_once_more() {
    let tv = SimulatedTv::start(key_only()).await;
    let mut stored = record(&tv, false);
    stored.set_supports_voice(false);
    let running = Running::with(stored, &tv, Profiles::built_in()).await;
    let mut remote = connect(&running).await;
    assert!(available(&mut remote, &running.voice_id()).await.is_null());
    // A Remote uses the TV.
    let response = remote
        .request(
            "subscribe_events",
            Some(json!({ "entity_ids": [running.id.clone()] })),
        )
        .await
        .expect("subscribed");
    assert_eq!(response["code"], 200, "{response}");
    let mut entity = Value::Null;
    for _ in 0..250 {
        entity = available(&mut remote, &running.voice_id()).await;
        if !entity.is_null() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(entity["entity_type"], "voice_assistant", "{entity}");
    assert!(
        running
            .store
            .get(&running.id)
            .expect("stored")
            .supports_voice()
    );
    // Once more, asking for voice: a voice session now reaches the TV.
    wait_tv(&tv, |r| r.sessions == 2 && r.open == 1).await;
    let response = remote
        .request(
            "subscribe_events",
            Some(json!({ "entity_ids": [running.voice_id()] })),
        )
        .await
        .expect("subscribed");
    assert_eq!(response["code"], 200, "{response}");
    wait_state(&mut remote, &running.voice_id(), "ON").await;
    assert_eq!(
        running
            .start_session(&mut remote, 4, json!({ "profile_id": "search" }))
            .await,
        200
    );
    assert_eq!(kind(&event(&mut remote).await), "ready");
    assert_eq!(tv.record().voice_requests.len(), 1);
    tokio::time::sleep(SILENCE).await;
    assert_eq!(tv.record().sessions, 2, "connected once more only");
    running.stop().await;
}

/// Spec `device-configuration` "Start with the TV switched off": the entities come from the
/// stored TV alone, without a connection.
#[tokio::test]
async fn a_tv_stored_with_voice_that_cannot_be_reached_offers_its_voice_entity() {
    let running = unreachable(1500).await;
    let mut remote = connect(&running).await;
    assert_eq!(
        available(&mut remote, &running.id).await["entity_type"],
        "media_player"
    );
    assert_eq!(
        available(&mut remote, &format!("remote.{}", running.id)).await["entity_type"],
        "remote"
    );
    assert_eq!(
        available(&mut remote, &running.voice_id()).await["entity_type"],
        "voice_assistant"
    );
    running.stop().await;
}

/// The driver for a TV with voice that nobody answers, stored with `connect_wait_ms`.
async fn unreachable(connect_wait_ms: u16) -> Running {
    let tv = SimulatedTv::start(full()).await;
    let mut stored = record(&tv, false);
    stored.options_mut().set_connect_wait_ms(connect_wait_ms);
    // Nobody answers at this address.
    stored.set_address("127.0.0.1");
    let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = closed.local_addr().expect("an address").port();
    drop(closed);
    Running::on(stored, Profiles::built_in(), |driver| {
        network(driver, (port, port))
    })
    .await
}

/// A voice start without a connection: the type of the end and how long it took.
async fn unavailable_start(running: &Running, remote: &mut TestRemote, session: u32) -> Duration {
    let started = Instant::now();
    assert_eq!(running.start_session(remote, session, json!({})).await, 200);
    let end = event(remote).await;
    let waited = started.elapsed();
    assert_eq!(kind(&end), "error SERVICE_UNAVAILABLE");
    waited
}

/// A TV with the default connection wait (the change connect-wait).
#[tokio::test]
async fn without_a_connection_the_session_is_unavailable_after_1_5_s() {
    let running = unreachable(1500).await;
    let mut remote = running.remote().await;
    let waited = unavailable_start(&running, &mut remote, 8).await;
    let wait = Duration::from_millis(1500);
    assert!(
        waited >= wait - Duration::from_millis(100) && waited < wait + Duration::from_millis(1500),
        "{waited:?}"
    );
    running.stop().await;
}

/// A TV with a connection wait of 0 does not wait (design D5 of the change connect-wait).
#[tokio::test]
async fn without_a_connection_and_a_wait_of_0_the_session_is_unavailable_at_once() {
    let running = unreachable(0).await;
    let mut remote = running.remote().await;
    let waited = unavailable_start(&running, &mut remote, 8).await;
    assert!(waited < Duration::from_millis(500), "{waited:?}");
    running.stop().await;
}

/// A changed connection wait applies to the next start, without a restart (design D5 of the
/// change connect-wait).
#[tokio::test]
async fn a_changed_connection_wait_applies_to_the_next_start() {
    let running = unreachable(0).await;
    let mut remote = running.remote().await;
    let waited = unavailable_start(&running, &mut remote, 8).await;
    assert!(waited < Duration::from_millis(500), "{waited:?}");

    // A new name too, to see when the entities have the change.
    running
        .store
        .devices()
        .update(&running.id, |tv| {
            tv.options_mut().set_connect_wait_ms(3000);
            tv.set_name("Bedroom");
        })
        .await
        .expect("stored");
    let mut renamed = false;
    for _ in 0..250 {
        let player = available(&mut remote, &running.id).await;
        renamed = player["name"]["en"] == "Bedroom";
        if renamed {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(renamed, "the entities have the change");
    let waited = unavailable_start(&running, &mut remote, 9).await;
    let wait = Duration::from_millis(3000);
    assert!(
        waited >= wait - Duration::from_millis(100) && waited < wait + Duration::from_millis(1500),
        "{waited:?}"
    );
    running.stop().await;
}

/// A TV with a connection wait of 3000 ms whose connection is ready 2.5 s after the start: the
/// session waits for it and starts (design D5 of the change connect-wait).
#[tokio::test]
async fn a_start_waits_up_to_the_tvs_connection_wait() {
    let tv = SimulatedTv::start(key_only()).await;
    let mut stored = record(&tv, false);
    stored.options_mut().set_connect_wait_ms(3000);
    let ports = (tv.remote_port(), tv.pairing_port());
    let running = Running::on(stored, Profiles::built_in(), |driver| {
        Slow::new(network(driver, ports))
    })
    .await;
    // The Remote's subscription makes the driver connect; the connection is ready 2.5 s later.
    let mut remote = running.remote().await;
    let started = Instant::now();
    assert_eq!(running.start_session(&mut remote, 8, json!({})).await, 200);
    assert_eq!(kind(&event(&mut remote).await), "ready");
    assert!(started.elapsed() >= WAKE_UP - Duration::from_millis(200));
    remote.voice_end(8).await.expect("sent");
    assert_eq!(kind(&event(&mut remote).await), "finished");
    assert_eq!(keys(&tv), [SEARCH]);
    running.stop().await;
}

#[tokio::test]
async fn a_start_waits_for_a_connection_that_is_being_made() {
    let tv = SimulatedTv::start(key_only()).await;
    // The connection is ready 800 ms after the TV's "remote start".
    let profile = br#"{"manufacturer": "Acme", "settle_ms": 800}"#;
    let profile = profiles::parse("acme.json", profile).expect("a profile");
    let running = Running::with(
        record(&tv, false),
        &tv,
        Profiles::new(vec![profile.profile]),
    )
    .await;
    let mut remote = running.remote().await;
    let started = Instant::now();
    assert_eq!(running.start_session(&mut remote, 8, json!({})).await, 200);
    assert_eq!(kind(&event(&mut remote).await), "ready");
    assert!(started.elapsed() >= Duration::from_millis(800));
    remote.voice_end(8).await.expect("sent");
    assert_eq!(kind(&event(&mut remote).await), "finished");
    assert_eq!(keys(&tv), [SEARCH]);
    running.stop().await;
}

#[tokio::test]
async fn a_rejected_push_to_talk_is_unavailable_and_the_next_session_uses_the_key() {
    let tv = SimulatedTv::start(TvConfig {
        push_to_talk_starts: false,
        ..full()
    })
    .await;
    let running = Running::start(&tv, true).await;
    let mut remote = running.remote().await;
    assert_eq!(running.start_session(&mut remote, 8, json!({})).await, 200);
    assert_eq!(kind(&event(&mut remote).await), "ready");
    remote.voice_begin(8, 1, 16000, "I16").await.expect("sent");
    remote.voice_data(8, &audio(0, 400)).await.expect("sent");
    assert_eq!(kind(&event(&mut remote).await), "error SERVICE_UNAVAILABLE");
    assert_eq!(tv.record().errors, [8]);

    // The next push-to-talk session on the connection uses the key.
    let code = running
        .start_session(&mut remote, 9, json!({ "profile_id": "ptt" }))
        .await;
    assert_eq!(code, 200);
    assert_eq!(kind(&event(&mut remote).await), "ready");
    remote.voice_end(9).await.expect("sent");
    assert_eq!(kind(&event(&mut remote).await), "finished");
    assert_eq!(keys(&tv), [SEARCH]);
    let record = tv.record();
    assert_eq!(
        (record.sessions, record.open),
        (1, 1),
        "the connection stays"
    );
    running.stop().await;
}

#[tokio::test]
async fn the_tv_ending_the_session_finishes_it() {
    let tv = SimulatedTv::start(key_only()).await;
    let running = Running::start(&tv, false).await;
    let mut remote = running.remote().await;
    assert_eq!(running.start_session(&mut remote, 8, json!({})).await, 200);
    assert_eq!(kind(&event(&mut remote).await), "ready");
    remote.voice_begin(8, 1, 16000, "I16").await.expect("sent");
    remote.voice_data(8, &audio(0, 400)).await.expect("sent");
    wait_tv(&tv, |r| r.voice_audio.len() == 400).await;
    tv.end_voice();
    assert_eq!(kind(&event(&mut remote).await), "finished");
    // Audio after the end does not reach the TV.
    let _ = remote.voice_data(8, &audio(0, 400)).await;
    tokio::time::sleep(SILENCE).await;
    let record = tv.record();
    assert_eq!(record.voice_audio.len(), 400, "{record:?}");
    assert_eq!(record.voice_ended_by_tv.len(), 1);
    assert!(record.voice_ends.is_empty(), "nothing sent back");
    running.stop().await;
}

#[tokio::test]
async fn another_announced_format_ends_the_session_at_the_tv() {
    let tv = SimulatedTv::start(key_only()).await;
    let running = Running::start(&tv, false).await;
    let mut remote = running.remote().await;
    assert_eq!(running.start_session(&mut remote, 8, json!({})).await, 200);
    assert_eq!(kind(&event(&mut remote).await), "ready");
    remote.voice_begin(8, 1, 8000, "I16").await.expect("sent");
    assert_eq!(kind(&event(&mut remote).await), "error INVALID_AUDIO");
    let record = wait_tv(&tv, |r| !r.voice_ends.is_empty()).await;
    assert_eq!(record.voice_ends, [record.voice_requests[0]]);
    running.stop().await;
}

#[tokio::test]
async fn a_remote_that_disconnects_or_starts_again_ends_the_session_at_the_tv() {
    let tv = SimulatedTv::start(key_only()).await;
    let running = Running::start(&tv, false).await;

    // A disconnect during a session.
    let mut remote = running.remote().await;
    assert_eq!(running.start_session(&mut remote, 8, json!({})).await, 200);
    assert_eq!(kind(&event(&mut remote).await), "ready");
    remote.close().await;
    let record = wait_tv(&tv, |r| r.voice_ends.len() == 1).await;
    assert_eq!(record.voice_ends, [record.voice_requests[0]]);

    // A new session of the same Remote while one runs.
    let mut remote = running.remote().await;
    assert_eq!(running.start_session(&mut remote, 9, json!({})).await, 200);
    assert_eq!(kind(&event(&mut remote).await), "ready");
    assert_eq!(running.start_session(&mut remote, 10, json!({})).await, 200);
    let mut ready = Value::Null;
    for _ in 0..3 {
        let next = event(&mut remote).await;
        if kind(&next) == "ready" {
            ready = next;
            break;
        }
    }
    assert_eq!(ready["session_id"], 10, "the second session begins");
    let record = wait_tv(&tv, |r| {
        r.voice_requests.len() == 3 && r.voice_ends.len() == 2
    })
    .await;
    assert_eq!(record.voice_ends, record.voice_requests[..2]);
    remote.voice_end(10).await.expect("sent");
    assert_eq!(kind(&event(&mut remote).await), "finished");
    let record = wait_tv(&tv, |r| r.voice_ends.len() == 3).await;
    assert_eq!(record.voice_ends, record.voice_requests);
    running.stop().await;
}
