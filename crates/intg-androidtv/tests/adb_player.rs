//! The media player of a TV with ADB (task 4.5 of the change adb-features), with the SDK's test
//! client `TestRemote`, a scripted TV and the simulated ADB device: the source list from what ADB
//! tells, the name of the app in front, and `select_source` with each row of the table of design D6.
//! The lists themselves are in `adb_lists.rs`, the commands of the device task in `adb.rs`.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::time::Duration;

use adb_client::core::launch::{Category, InputMethod, app_command, input_command};
use adb_client::launch::TvApp;
use fake_tv::adb::helper::{HelperApp, HelperConfig};
use fake_tv::adb::{AdbRecord, Script, SimulatedAdb};
use fake_tv::shield::{ShieldConfig, SimulatedShield, app};
use intg_androidtv::apps::Apps;
use intg_androidtv::device::registry::Devices;
use intg_androidtv::device::task::ADB_COMMAND_LIMIT;
use intg_androidtv::entities::MediaPlayers;
use intg_androidtv::profiles::Profiles;
use intg_androidtv::store::{Tv, TvStore};
use serde_json::{Value, json};
use support::adb::{
    A, TV, adb_tv, allowing, front_of, has_inputs, helper, input_id, keep, readings, shows_input,
    user_set,
};
use support::devices::{AdbAnswer, Answer, Driver, ScriptedNetwork, pass, shield_pairing, tv};
use support::{TestDir, eventually};
use ucr_integration_testing::TestRemote;

const SECOND: Duration = Duration::from_secs(1);

const KODI: &str = "org.xbmc.kodi";
const NETFLIX: &str = "com.netflix.ninja";
const EXAMPLE: &str = "com.example.app";

/// The key codes of HDMI 1 and Composite 1, as one short press.
const PRESS_HDMI_1: &str = "key 243 SHORT";
const PRESS_COMPOSITE_1: &str = "key 247 SHORT";

/// What `am start` prints for something that was started, and for something that is not there.
const STARTING: &str = "Starting: Intent { act=android.intent.action.MAIN }\n";
const MISSING: &str = "Error: Activity class does not exist.\n";

/// The source list of the TV set with every answer and these three apps.
const LIST: [&str; 7] = [
    "Console",
    "HDMI 2 (Game)",
    "HDMI 4",
    "AV",
    "Example",
    "Kodi",
    "Netflix",
];

/// The lists as `apps.json` holds them: `Console` at port 1, two inputs without a port, and apps.
fn kept_lists() -> String {
    let input = |hardware, name: &str| json!({ "id": input_id(hardware), "name": name });
    let mut console = input(2, "Console");
    console["port"] = json!(1);
    let app = |package: &str, name: &str| json!({ "package": package, "name": name, "activity": format!("{package}.Main") });
    json!({
        "version": 1,
        "read": "2026-12-19T10:00:00Z",
        "apps": [app(EXAMPLE, "Example"), app(KODI, "Kodi"), app(NETFLIX, "Netflix")],
        "inputs": [console, input(6, "Composite 1"), input(7, "Component")],
        "inputs_from": ["shell"],
    })
    .to_string()
}

/// The helper of the TV set with these apps, by package and name.
fn with_apps(apps: &[(&str, &str)]) -> HelperConfig {
    HelperConfig {
        apps: apps
            .iter()
            .map(|(package, name)| HelperApp::new(package, &format!("{package}.Main"), name))
            .collect(),
        ..helper(&[])
    }
}

fn three_apps() -> HelperConfig {
    with_apps(&[(EXAMPLE, "Example"), (KODI, "Kodi"), (NETFLIX, "Netflix")])
}

/// What the TV is asked over ADB to open an app of [`with_apps`].
fn open(package: &str) -> String {
    let activity = format!("{package}.Main");
    app_command(package, &activity, Category::LeanbackLauncher).expect("a command")
}

/// What the TV is asked over ADB to show an input, by the number of its hardware.
fn show(hardware: u8) -> String {
    input_command(&input_id(hardware), InputMethod::default()).expect("a command")
}

/// What the TV was asked to start over ADB, in order.
fn started(record: &AdbRecord) -> Vec<String> {
    let commands = record.streams.iter().map(|stream| &stream.command);
    let started = commands.filter(|command| {
        ["am ", "input "]
            .iter()
            .any(|start| command.starts_with(start))
    });
    started.cloned().collect()
}

/// The driver with its media players, one TV at [`A`], its simulated ADB device, and a Remote.
struct Player {
    driver: Driver,
    devices: Devices,
    store: TvStore,
    net: ScriptedNetwork,
    adb: SimulatedAdb,
    remote: TestRemote,
    _data: TestDir,
    _dir: TestDir,
}

impl Player {
    /// The driver with the stored TV `tv`, whose ADB is a TV set with `helper`; nobody answers there
    /// if it is `None`. `data` is the data directory.
    async fn start(
        tv: Tv,
        net: ScriptedNetwork,
        helper: Option<HelperConfig>,
        data: TestDir,
    ) -> Self {
        let adb = SimulatedAdb::start(allowing()).await;
        has_inputs(&adb);
        // An app is in front in these tests.
        shows_input(&adb, None);
        for hardware in 2..=6 {
            adb.set_command(&show(hardware), Script::output(STARTING));
        }
        for package in [EXAMPLE, KODI, NETFLIX] {
            adb.set_command(&open(package), Script::output(STARTING));
        }
        net.answer(A, Answer::Accept);
        if let Some(helper) = helper {
            adb.set_helper(helper);
            net.scripted_adb().answer(AdbAnswer::Device(adb.port()));
        }
        let dir = TestDir::new();
        let (store, _) = TvStore::open(dir.path()).await.expect("a store");
        store.devices().replace(vec![tv]).await.expect("stored");
        let driver = Driver::start().await;
        let devices = Devices::start_with_data_dir(
            driver.handle.clone(),
            store.clone(),
            MediaPlayers::new(Profiles::built_in(), Apps::built_in()),
            net.clone(),
            Some(data.path().to_path_buf()),
        );
        // Longer than the limit of a selection, so that a "timeout" arrives.
        let remote = TestRemote::builder(driver.addr)
            .timeout(ADB_COMMAND_LIMIT * 4)
            .connect()
            .await
            .expect("connect");
        Self {
            driver,
            devices,
            store,
            net,
            adb,
            remote,
            _data: data,
            _dir: dir,
        }
    }

    /// A TV set with ADB and three apps, used by the Remote, whose lists were read.
    async fn read() -> Self {
        let helper = Some(three_apps());
        let mut player = Self::start(
            adb_tv(TV, A),
            ScriptedNetwork::default(),
            helper,
            TestDir::new(),
        )
        .await;
        player.subscribe().await;
        player.source_list(&LIST).await;
        player
    }

    /// Subscribes to the media player: the TV is used and connected.
    async fn subscribe(&mut self) {
        for _ in 0..100 {
            let entities = json!({ "entity_ids": [TV] });
            let response = self.remote.request("subscribe_events", Some(entities));
            if response.await.expect("a response")["code"] == 200 {
                self.net.wait_for(|record| record.open == 1).await;
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the media player is not there");
    }

    /// The attributes of the media player now; `null` before it is there.
    async fn attributes(&mut self) -> Value {
        let response = self.remote.request("get_entity_states", None).await;
        let response = response.expect("states");
        let entities = response["msg_data"].as_array().expect("a list");
        entities
            .iter()
            .find(|entity| entity["entity_id"] == TV)
            .map(|entity| entity["attributes"].clone())
            .unwrap_or_default()
    }

    /// Waits until the attributes of the media player satisfy `condition`.
    async fn attributes_where(&mut self, condition: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..500 {
            let now = self.attributes().await;
            if condition(&now) {
                return now;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("attributes: {:?}", self.attributes().await);
    }

    /// Waits until the source list is `list`.
    async fn source_list<S: AsRef<str>>(&mut self, list: &[S]) -> Value {
        let list: Vec<&str> = list.iter().map(AsRef::as_ref).collect();
        let expected = json!(list);
        self.attributes_where(|a| a["source_list"] == expected)
            .await
    }

    /// Waits until the app in front is named `name`, in `source` and as the title.
    async fn names_the_app(&mut self, name: &str) {
        self.attributes_where(|a| a["source"] == name && a["media_title"] == name)
            .await;
    }

    /// The TV reports the app in front, on the session of this test, and tells its helper program
    /// the same.
    fn show_app(&self, package: &str) {
        let app = package.to_owned();
        self.net.session(0).report(|state| state.current_app = app);
        self.adb.change_helper(front_of(package));
    }

    /// Selects `source`; the status of the response.
    async fn select(&mut self, source: &str) -> i64 {
        let data = json!({
            "entity_type": "media_player",
            "entity_id": TV,
            "cmd_id": "select_source",
            "params": { "source": source },
        });
        let response = self.remote.request("entity_command", Some(data)).await;
        response.expect("a response")["code"]
            .as_i64()
            .unwrap_or_default()
    }

    /// Selects `source` and expects "ok", and what the TV was asked for meanwhile: over ADB and over
    /// the remote connection.
    async fn selects(&mut self, source: &str, over_adb: &[String], over_remote: &[&str]) {
        let adb = started(&self.adb.record()).len();
        let remote = self.net.record().lines().len();
        assert_eq!(self.select(source).await, 200, "{source}");
        assert_eq!(started(&self.adb.record())[adb..], *over_adb, "{source}");
        assert_eq!(
            self.net.record().lines()[remote..],
            *over_remote,
            "{source}"
        );
    }

    async fn change(&self, change: impl FnOnce(&mut Tv)) {
        let changed = self.store.devices().update(TV, change).await;
        changed.expect("stored");
    }

    async fn stop(self) {
        self.devices.stop().await;
        self.driver.stop().await;
    }
}

/// Specs "Before ADB answers", "A TV with ADB", "An app of a TV with ADB", "The lists are read at
/// every ADB connection and kept": the list arrives, changes, and goes with ADB; the app in front has
/// the name of the list as long as there is one.
#[tokio::test]
async fn the_source_list_and_the_name_of_the_app_follow_what_adb_tells() {
    let built_in = Apps::built_in().source_list();
    let net = ScriptedNetwork::default();
    let mut player = Player::start(adb_tv(TV, A), net, None, TestDir::new()).await;
    player.subscribe().await;
    player.show_app(EXAMPLE);
    // Not read yet: as a TV without ADB.
    player.names_the_app(EXAMPLE).await;
    player.source_list(&built_in).await;

    // It arrives while the app is in front.
    let in_front = |helper| HelperConfig {
        foreground: front_of(EXAMPLE),
        ..helper
    };
    player.adb.set_helper(in_front(three_apps()));
    let device = AdbAnswer::Device(player.adb.port());
    player.net.scripted_adb().answer(device);
    player.source_list(&LIST).await;
    player.names_the_app("Example").await;

    // It changes: the app is named otherwise on the TV, one is gone, one is new.
    let changed = with_apps(&[(EXAMPLE, "Renamed"), (NETFLIX, "Netflix"), ("a.b", "Arte")]);
    player.adb.set_helper(in_front(changed));
    user_set(&player.adb, &[(2, "Player")], &[]);
    player.net.session(0).end();
    player.adb.close_connections();
    let list = [
        "Player",
        "HDMI 2 (Game)",
        "HDMI 3",
        "HDMI 4",
        "AV",
        "Arte",
        "Netflix",
        "Renamed",
    ];
    player.source_list(&list).await;
    player.names_the_app("Renamed").await;

    // ADB is turned off: everything as without it.
    player.change(|tv| tv.set_adb(None)).await;
    player.source_list(&built_in).await;
    player.names_the_app(EXAMPLE).await;
    player.selects("HDMI 1", &[], &[PRESS_HDMI_1]).await;
    player.selects("Player", &[], &["app Player"]).await;
    player.stop().await;
}

/// Design D6 with ADB connected: an input and an app by their names in any case, an app by its
/// package, an input by its port whatever its name is (spec "A button from before ADB"), each once
/// over ADB and by nothing else. What the lists do not hold is as without ADB.
#[tokio::test]
async fn a_selected_input_or_app_is_asked_for_over_adb() {
    let mut player = Player::read().await;
    player.selects("Console", &[show(2)], &[]).await;
    player.selects("hdmi 2 (game)", &[show(3)], &[]).await;
    player.selects("HDMI 1", &[show(2)], &[]).await;
    player.selects("AV", &[show(6)], &[]).await;
    player.selects("kodi", &[open(KODI)], &[]).await;
    player.selects(EXAMPLE, &[open(EXAMPLE)], &[]).await;
    player.selects("Netflix", &[open(NETFLIX)], &[]).await;

    // The user hid HDMI 3; HBO Max is not installed; a link.
    player.selects("HDMI 3", &[], &["key 245 SHORT"]).await;
    let link = "app https://play.hbomax.com";
    player.selects("HBO Max", &[], &[link]).await;
    let link = "https://www.example.com/";
    player.selects(link, &[], &[&format!("app {link}")]).await;
    player.stop().await;
}

/// Specs "Removed on the TV", "No answer", and a connection that ends meanwhile: the result is the
/// TV's, and there is no other way for a request that was sent.
#[tokio::test]
async fn a_selection_the_tv_does_not_take_has_its_result_and_no_fallback() {
    let mut player = Player::read().await;
    // Not there any more, an app and an input: "not found", and the lists are read again.
    player.adb.set_helper(with_apps(&[(NETFLIX, "Netflix")]));
    let missing = || Script::answer("", MISSING, 1);
    player.adb.set_command(&open(KODI), missing());
    assert_eq!(player.select("Kodi").await, 404);
    let list = ["Console", "HDMI 2 (Game)", "HDMI 4", "AV", "Netflix"];
    player.source_list(&list).await;
    assert_eq!(readings(&player.adb.record()), 2);
    user_set(&player.adb, &[], &[2, 3, 4]);
    player.adb.set_command(&show(2), missing());
    assert_eq!(player.select("Console").await, 404);
    player.source_list(&["HDMI 4", "AV", "Netflix"]).await;
    assert_eq!(readings(&player.adb.record()), 3);

    // No answer: "timeout" after 5 seconds.
    player.adb.set_command(&open(NETFLIX), Script::Endless);
    let before = started(&player.adb.record()).len();
    let asked = |record: &AdbRecord| started(record).len() > before;
    let device = &player.adb;
    let wait = async {
        device.wait_for(asked).await;
        pass(ADB_COMMAND_LIMIT - SECOND).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        pass(SECOND).await;
    };
    let data = json!({
        "entity_type": "media_player",
        "entity_id": TV,
        "cmd_id": "select_source",
        "params": { "source": "Netflix" },
    });
    let selected = player.remote.request("entity_command", Some(data.clone()));
    let (response, ()) = tokio::join!(selected, wait);
    assert_eq!(response.expect("a response")["code"], 408);

    // The connection ends after the request was sent: "service unavailable".
    let before = started(&player.adb.record()).len();
    let asked = |record: &AdbRecord| started(record).len() > before;
    let device = &player.adb;
    let end = async {
        device.wait_for(asked).await;
        device.close_connections();
    };
    let selected = player.remote.request("entity_command", Some(data));
    let (response, ()) = tokio::join!(selected, end);
    assert_eq!(response.expect("a response")["code"], 503);
    let lines = player.net.record().lines();
    assert_eq!(lines, [] as [&str; 0], "no fallback");
    player.stop().await;
}

/// Specs "Driver restart", "ADB not connected", "Another connector with a key", "An input without a
/// key": the kept lists are the source list, and the selection takes the way that needs no ADB.
#[tokio::test]
async fn without_a_connection_the_kept_lists_stay_and_the_fallback_is_used() {
    let data = TestDir::new();
    keep(&data, TV, &kept_lists());
    let net = ScriptedNetwork::default();
    let mut player = Player::start(adb_tv(TV, A), net, None, data).await;
    let list = [
        "Console",
        "Composite 1",
        "Component",
        "Example",
        "Kodi",
        "Netflix",
    ];
    player.subscribe().await;
    player.source_list(&list).await;
    player.show_app(EXAMPLE);
    player.names_the_app("Example").await;

    player.selects("Console", &[], &[PRESS_HDMI_1]).await;
    player.selects("HDMI 1", &[], &[PRESS_HDMI_1]).await;
    player
        .selects("composite 1", &[], &[PRESS_COMPOSITE_1])
        .await;
    player.selects("Netflix", &[], &["app netflix://"]).await;
    // The remote connection opens a package by its Play Store link.
    player.selects("Kodi", &[], &["app org.xbmc.kodi"]).await;
    player.selects(EXAMPLE, &[], &["app com.example.app"]).await;
    let sent = player.net.record().lines().len();
    assert_eq!(player.select("Component").await, 503);
    assert_eq!(player.net.record().lines().len(), sent);
    player.source_list(&list).await;
    player.stop().await;
}

/// Specs "An input named as an app" and "A button of a built-in app from before ADB": both have an
/// addition, and each name selects its own. The name without it opens the app.
#[tokio::test]
async fn an_input_and_an_app_with_one_name_are_told_apart() {
    let net = ScriptedNetwork::default();
    let helper = Some(three_apps());
    let mut player = Player::start(adb_tv(TV, A), net, helper, TestDir::new()).await;
    user_set(&player.adb, &[(2, "Kodi")], &[3, 4, 5, 6]);
    player.subscribe().await;
    let list = [
        "Kodi (HDMI 1)",
        "Example",
        "Kodi (org.xbmc.kodi)",
        "Netflix",
    ];
    player.source_list(&list).await;
    player.show_app(KODI);
    player.names_the_app("Kodi (org.xbmc.kodi)").await;
    player.selects("Kodi (HDMI 1)", &[show(2)], &[]).await;
    let app = "Kodi (org.xbmc.kodi)";
    player.selects(app, &[open(KODI)], &[]).await;
    player.selects("Kodi", &[open(KODI)], &[]).await;
    player.stop().await;
}

/// Spec "A Sony TV": an input at an HDMI port by its key over ADB, another one by the TV app of Sony.
#[tokio::test]
async fn a_sony_tv_shows_an_input_by_the_key_of_its_port() {
    let mut sony = adb_tv(TV, A);
    sony.set_manufacturer("Sony".to_owned());
    sony.set_model("BRAVIA 4K VH2".to_owned());
    let net = ScriptedNetwork::default();
    let mut player = Player::start(sony, net, Some(three_apps()), TestDir::new()).await;
    let key = |port: u8| format!("input keyevent KEYCODE_TV_INPUT_HDMI_{port}");
    let app = input_command(&input_id(6), InputMethod::TvApp(TvApp::Sony)).expect("a command");
    for command in [&key(1), &key(2), &app] {
        player.adb.set_command(command, Script::output(""));
    }
    player.subscribe().await;
    player.source_list(&LIST).await;
    player.selects("HDMI 2 (Game)", &[key(2)], &[]).await;
    player.selects("Console", &[key(1)], &[]).await;
    player.selects("AV", &[app], &[]).await;
    player.stop().await;
}

/// Spec "The helper cannot run": the inputs of the TV before the built-in apps, which are opened and
/// named as without ADB.
#[tokio::test]
async fn without_the_helper_the_inputs_come_before_the_built_in_apps() {
    let net = ScriptedNetwork::default();
    let mut player = Player::start(adb_tv(TV, A), net, None, TestDir::new()).await;
    let device = AdbAnswer::Device(player.adb.port());
    player.net.scripted_adb().answer(device);
    player.subscribe().await;
    let mut list = ["Console", "HDMI 2", "HDMI 4", "Composite"]
        .map(str::to_owned)
        .to_vec();
    list.extend(Apps::built_in().source_list());
    player.source_list(&list).await;
    player.show_app(NETFLIX);
    player.names_the_app("Netflix").await;
    player.selects("Console", &[show(2)], &[]).await;
    player.selects("Netflix", &[], &["app netflix://"]).await;
    player.stop().await;
}

/// Specs "A SHIELD paired for its apps keeps the SHIELD's list", "Both set up": the inputs are ADB's;
/// the apps, their names and their start are the SHIELD's, until its apps are turned off.
#[tokio::test]
async fn a_paired_shield_starts_its_apps_itself_and_shows_the_inputs_over_adb() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    shield.set_apps(vec![
        app(KODI, "Kodi of the SHIELD"),
        app(NETFLIX, "Netflix"),
    ]);
    let net = ScriptedNetwork::default();
    net.shield_at(shield.port());
    let mut both = adb_tv(TV, A);
    both.set_shield(Some(shield_pairing(&shield, "0123456789abcdef")));
    let mut player = Player::start(both, net, Some(three_apps()), TestDir::new()).await;
    player.subscribe().await;
    let inputs = &LIST[..4];
    let list = [inputs, &["Kodi of the SHIELD", "Netflix"]].concat();
    player.source_list(&list).await;
    player.show_app(KODI);
    player.names_the_app("Kodi of the SHIELD").await;
    eventually("the SHIELD", || shield.record().connections == 1).await;
    player.selects("Netflix", &[], &[]).await;
    player.selects(KODI, &[], &[]).await;
    assert_eq!(shield.record().launches, [NETFLIX, KODI]);
    player.selects("Console", &[show(2)], &[]).await;

    // The SHIELD's apps are turned off: ADB's.
    player.change(|tv| tv.set_shield(None)).await;
    player.source_list(&LIST).await;
    player.names_the_app("Kodi").await;
    player.selects("Netflix", &[open(NETFLIX)], &[]).await;
    assert_eq!(shield.record().launches.len(), 2);
    player.stop().await;
}

/// A TV without ADB next to a device that would tell something: nothing of it is shown.
#[tokio::test]
async fn a_tv_without_adb_is_as_before() {
    let net = ScriptedNetwork::default();
    let helper = Some(three_apps());
    let mut player = Player::start(tv(TV, A), net, helper, TestDir::new()).await;
    player.subscribe().await;
    player.show_app(EXAMPLE);
    player.names_the_app(EXAMPLE).await;
    player.source_list(&Apps::built_in().source_list()).await;
    player.selects("HDMI 1", &[], &[PRESS_HDMI_1]).await;
    player.selects("Netflix", &[], &["app netflix://"]).await;
    assert_eq!(player.adb.record().connections, 0);
    player.stop().await;
}
