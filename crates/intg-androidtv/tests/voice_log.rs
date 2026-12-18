//! The log of voice sessions holds no audio, and a rejected push-to-talk is a warning that names
//! the TV (design D14 of the change voice-assistant). Alone in its test program: the log of one
//! thread is captured, and no other test may meet the same log lines first without it.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::path::Path;
use std::time::Duration;

use fake_tv::{SimulatedTv, TvConfig};
use intg_androidtv::apps::Apps;
use intg_androidtv::device::network::TvNetwork;
use intg_androidtv::device::registry::Devices;
use intg_androidtv::entities::MediaPlayers;
use intg_androidtv::profiles::Profiles;
use intg_androidtv::store::{Tv, TvStore};
use serde_json::{Value, json};
use support::devices::{Driver, identity};
use support::{CapturedLog, TestDir};
use ucr_integration_testing::RemoteSimulator;

/// Audio whose bytes no other log text has: a pattern of 0xA7, 0x3D, 0xE9.
fn audio(len: usize) -> Vec<u8> {
    [0xA7_u8, 0x3D, 0xE9]
        .into_iter()
        .cycle()
        .take(len)
        .collect()
}

async fn start(remote: &mut RemoteSimulator, voice: &str, session: u32, profile: &str) {
    let data = json!({
        "entity_type": "voice_assistant",
        "entity_id": voice,
        "cmd_id": "voice_start",
        "params": { "session_id": session, "profile_id": profile }
    });
    let response = remote
        .request("entity_command", Some(data))
        .await
        .expect("a response");
    assert_eq!(response["code"], 200, "{response}");
}

async fn event(remote: &mut RemoteSimulator) -> Value {
    let event = remote
        .expect_event("assistant_event")
        .await
        .expect("an assistant event");
    event["msg_data"].clone()
}

#[tokio::test]
async fn no_line_holds_audio_and_a_rejected_push_to_talk_is_a_warning_naming_the_tv() {
    let log = CapturedLog::start();
    let tv = SimulatedTv::start(TvConfig {
        push_to_talk_starts: false,
        ..TvConfig::default()
    })
    .await;
    let mut record = Tv::new(tv.device_id());
    record.set_name("Living room");
    record.set_address(tv.address());
    record.set_identity(Some(identity()));
    record.set_supports_push_to_talk(true);
    record.options_mut().voice = true;
    let id = record.id().to_owned();
    let voice = format!("voice_assistant.{id}");
    let dir = TestDir::new();
    let (store, _) = TvStore::open(dir.path()).await.expect("a store");
    store.devices().replace(vec![record]).await.expect("stored");
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
    let hooks = MediaPlayers::new(Profiles::built_in(), Apps::load(&config));
    let driver = Driver::start().await;
    let network =
        TvNetwork::new(driver.handle.discovery()).with_ports(tv.remote_port(), tv.pairing_port());
    let devices = Devices::start(driver.handle.clone(), store.clone(), hooks, network);
    let mut remote = RemoteSimulator::builder(driver.addr)
        .timeout(Duration::from_secs(10))
        .connect()
        .await
        .expect("connect");
    let response = remote
        .request("subscribe_events", Some(json!({ "entity_ids": [voice] })))
        .await
        .expect("subscribed");
    assert_eq!(response["code"], 200);

    // Push-to-talk, rejected by the TV.
    start(&mut remote, &voice, 8, "ptt").await;
    assert_eq!(event(&mut remote).await["type"], "ready");
    remote.voice_begin(8, 1, 16000, "I16").await.expect("sent");
    remote.voice_data(8, &audio(400)).await.expect("sent");
    assert_eq!(
        event(&mut remote).await["data"]["code"],
        "SERVICE_UNAVAILABLE"
    );

    // An unknown profile: the search key, with the audio.
    start(&mut remote, &voice, 9, "assistant").await;
    assert_eq!(event(&mut remote).await["type"], "ready");
    remote.voice_begin(9, 1, 16000, "I16").await.expect("sent");
    for _ in 0..3 {
        remote.voice_data(9, &audio(320)).await.expect("sent");
    }
    remote.voice_end(9).await.expect("sent");
    assert_eq!(event(&mut remote).await["type"], "finished");
    tokio::time::timeout(
        Duration::from_secs(5),
        tv.wait_for(|r| r.voice_audio.len() == 960),
    )
    .await
    .expect("the audio at the TV");
    devices.stop().await;
    driver.stop().await;

    let text = log.text();
    let lines: Vec<&str> = text.lines().collect();
    let rejected = lines
        .iter()
        .find(|line| line.contains("rejected push-to-talk"))
        .unwrap_or_else(|| panic!("{text}"));
    assert!(rejected.starts_with("WARN "), "{rejected}");
    assert!(rejected.contains(&id), "{rejected}");
    let unknown = lines
        .iter()
        .find(|line| line.contains("unknown voice profile"))
        .unwrap_or_else(|| panic!("{text}"));
    assert!(unknown.starts_with("WARN "), "{unknown}");
    assert!(unknown.contains("assistant"), "{unknown}");
    assert!(text.contains("a voice session began"), "{text}");
    assert!(
        text.contains("the Remote ended the voice session"),
        "{text}"
    );
    // No audio, in any form a log line could hold it.
    for needle in ["167, 61, 233", "a73de9", "A73DE9", "\\xa7", "pz3p"] {
        assert!(!text.contains(needle), "{needle} in the log");
    }
}
