//! The driver of the tests of the user's own shell commands (phase 7 of the change adb-features):
//! the entities of one TV with the SDK's test client, a scripted TV and the simulated ADB device.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::Duration;

use fake_tv::adb::{Script, SimulatedAdb, StreamRecord};
use intg_androidtv::apps::Apps;
use intg_androidtv::device::registry::Devices;
use intg_androidtv::device::task::ADB_COMMAND_LIMIT;
use intg_androidtv::entities::MediaPlayers;
use intg_androidtv::profiles::{Profiles, parse};
use intg_androidtv::store::{Tv, TvStore};
use serde_json::{Value, json};
use ucr_integration_testing::TestRemote;

use super::adb::{A, TV, allowing};
use super::devices::{AdbAnswer, Answer, Driver, ScriptedNetwork};
use super::{TestDir, eventually};

/// The text of the shell command `AUDIO_TV` of the TV's profile.
pub const AUDIO_TV: &str = "settings put global example 0";

/// The profile of the TV: `AUDIO_TV` over ADB, `APPS` as a key.
const PROFILE: &[u8] = br#"{"manufacturer": "default", "features": ["on_off", "home"],
    "simple_commands": ["APPS", "AUDIO_TV"], "command_map": {
        "APPS": {"keycode": "HOME"},
        "AUDIO_TV": {"adb": "settings put global example 0"}}}"#;

/// The driver with the entities of one TV, and a Remote that uses them.
pub struct Commanded {
    pub driver: Driver,
    pub devices: Devices,
    pub store: TvStore,
    pub net: ScriptedNetwork,
    pub adb: SimulatedAdb,
    pub remote: TestRemote,
    _dir: TestDir,
}

/// The identifier of the remote entity of the TV.
pub fn remote_id() -> String {
    format!("remote.{TV}")
}

/// `send_cmd` of `name`.
pub fn send_cmd(name: &str) -> Value {
    message("remote", "send_cmd", json!({ "command": name }))
}

/// `send_cmd` of `name` as a page of the Remote sends it while the button is held.
pub fn held(name: &str) -> Value {
    let params = json!({ "command": name, "repeat": 4, "press": true });
    message("remote", "send_cmd", params)
}

pub fn sequence(names: &[&str]) -> Value {
    message("remote", "send_cmd_sequence", json!({ "sequence": names }))
}

pub fn message(kind: &str, cmd: &str, params: Value) -> Value {
    let id = if kind == "remote" {
        remote_id()
    } else {
        TV.to_owned()
    };
    json!({ "entity_type": kind, "entity_id": id, "cmd_id": cmd, "params": params })
}

impl Commanded {
    /// The TV `tv`, connected. Its ADB is the simulated device if `reached` says so, and it is
    /// connected then; else nobody answers.
    pub async fn start(tv: Tv, reached: bool) -> Self {
        let adb = SimulatedAdb::start(allowing()).await;
        let net = ScriptedNetwork::default();
        net.answer(A, Answer::Accept);
        if reached {
            net.scripted_adb().answer(AdbAnswer::Device(adb.port()));
        }
        let dir = TestDir::new();
        let (store, _) = TvStore::open(dir.path()).await.expect("a store");
        store.devices().replace(vec![tv]).await.expect("stored");
        let profile = parse("default.json", PROFILE).expect("a profile");
        assert!(profile.skipped.is_empty(), "{:?}", profile.skipped);
        let driver = Driver::start().await;
        let devices = Devices::start(
            driver.handle.clone(),
            store.clone(),
            MediaPlayers::new(Profiles::new(vec![profile.profile]), Apps::built_in()),
            net.clone(),
        );
        // Longer than the limit of a command, so that a "timeout" arrives.
        let mut remote = TestRemote::builder(driver.addr)
            .timeout(ADB_COMMAND_LIMIT * 4)
            .connect()
            .await
            .expect("connect");
        let ids = json!({ "entity_ids": [TV, remote_id()] });
        let mut subscribed = false;
        for _ in 0..250 {
            let response = remote.request("subscribe_events", Some(ids.clone())).await;
            subscribed = response.expect("a response")["code"] == 200;
            if subscribed {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(subscribed, "the entities are not there");
        net.wait_for(|record| record.open == 1).await;
        let commanded = Self {
            driver,
            devices,
            store,
            net,
            adb,
            remote,
            _dir: dir,
        };
        if reached && commanded.has_adb() {
            commanded.net.scripted_adb().connected(1).await;
        }
        commanded
    }

    fn has_adb(&self) -> bool {
        self.store.get(TV).is_some_and(|tv| tv.adb().is_some())
    }

    /// Sends the message of a command; the code and the text of the response.
    pub async fn answer(&mut self, message: Value) -> (i64, String) {
        let response = self.remote.request("entity_command", Some(message)).await;
        let response = response.expect("a response");
        let text = response["msg_data"]["message"].as_str().unwrap_or_default();
        (
            response["code"].as_i64().unwrap_or_default(),
            text.to_owned(),
        )
    }

    /// Sends the message of a command; the code of the response.
    pub async fn code(&mut self, message: Value) -> i64 {
        self.answer(message).await.0
    }

    /// How often the TV was asked to run `command`.
    pub fn runs(&self, command: &str) -> usize {
        self.streams(command).len()
    }

    pub fn streams(&self, command: &str) -> Vec<StreamRecord> {
        let streams = self.adb.record().streams;
        let of = |stream: &StreamRecord| stream.command == command;
        streams.into_iter().filter(of).collect()
    }

    /// The simple commands of the entity `id` in the available entities.
    pub async fn simple_commands(&mut self, id: &str) -> Vec<String> {
        let response = self.remote.request("get_available_entities", None).await;
        let response = response.expect("entities");
        let entities = response["msg_data"]["available_entities"].as_array();
        let entity = entities
            .expect("a list")
            .iter()
            .find(|entity| entity["entity_id"] == id)
            .expect("the entity");
        let commands = entity["options"]["simple_commands"].as_array();
        let commands = commands.expect("simple commands").iter();
        commands
            .map(|name| name.as_str().unwrap_or_default().to_owned())
            .collect()
    }

    /// Waits until the TV runs `command` for the `count`th time.
    pub async fn wait_runs(&self, command: &str, count: usize) {
        eventually(command, || self.runs(command) == count).await;
    }

    pub async fn stop(self) {
        self.devices.stop().await;
        self.driver.stop().await;
    }
}

/// A command that runs for `delay` and then ends well.
pub fn after(delay: Duration) -> Script {
    Script::Answer {
        stdout: Vec::new(),
        stderr: Vec::new(),
        exit_code: 0,
        delay,
    }
}
