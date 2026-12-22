//! The driver of the tests of ADB (the change adb-features): the registry of the TVs with a data
//! directory, a network scripted in memory with an accepting TV, and the simulated ADB device,
//! which the network's ADB connector reaches when the test says so.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use adb_client::core::query::{input_labels, inputs};
use fake_tv::adb::helper::{HelperApp, HelperConfig, HelperForeground, HelperInput};
use fake_tv::adb::{AdbAuth, AdbConfig, AdbRecord, KeyAuth, Script, SimulatedAdb};
use intg_androidtv::adb;
use intg_androidtv::adb::sources::Lists;
use intg_androidtv::device::commands::{AdbCommand, Command, CommandError};
use intg_androidtv::device::registry::Devices;
use intg_androidtv::installed::file;
use intg_androidtv::store::{Adb, Tv, TvStore};
use ucr_integration_testing::TestRemote;

use super::devices::{
    AdbAnswer, Answer, Driver, ScriptedAdb, ScriptedNetwork, TestHooks, pass, remote, tv,
};
use super::{TestDir, eventually};

pub const A: &str = "192.0.2.1";
pub const TV: &str = "0A1B2C3D4E01";
pub const OTHER: &str = "0A1B2C3D4E02";
/// The port of the stored member; the scripted connector says which device answers there.
pub const PORT: u16 = 5555;

/// A key made for the tests of this program.
pub struct TestKey {
    pub pem: String,
    /// The form a TV keeps of it.
    pub public_form: String,
}

impl TestKey {
    fn generate() -> Self {
        let key = adb_client::Key::generate().expect("a key");
        Self {
            pem: key.to_pkcs8_pem().to_string(),
            public_form: key.public_form("test@example").expect("a public form"),
        }
    }
}

/// The key of the stored member.
pub fn key() -> &'static TestKey {
    static KEY: OnceLock<TestKey> = OnceLock::new();
    KEY.get_or_init(TestKey::generate)
}

/// Another key.
pub fn other_key() -> &'static TestKey {
    static KEY: OnceLock<TestKey> = OnceLock::new();
    KEY.get_or_init(TestKey::generate)
}

/// Every part of the key and of its public form that would tell it.
pub fn secrets(key: &TestKey) -> Vec<&str> {
    let pem = key.pem.lines().filter(|line| !line.starts_with("-----"));
    let public = key.public_form.split(' ').next().expect("the key");
    // The public form is one long text: a cut one counts, too.
    let parts = public.as_bytes().chunks(32);
    let parts = parts.map(|part| std::str::from_utf8(part).expect("ASCII"));
    pem.chain(parts).filter(|part| part.len() >= 16).collect()
}

/// A TV at `address` with ADB and the key of the tests.
pub fn adb_tv(id: &str, address: &str) -> Tv {
    let mut tv = tv(id, address);
    tv.set_adb(Some(Adb::new(key().pem.clone(), PORT)));
    tv
}

/// A device that asks for a key and allows the one of the tests.
pub fn allowing() -> AdbConfig {
    AdbConfig::default().with_keys(KeyAuth::allowing(vec![key().public_form.clone()]))
}

/// A device that asks for a key and knows none.
pub fn knowing_no_key() -> AdbConfig {
    AdbConfig::default().with_keys(KeyAuth::allowing(Vec::new()))
}

/// A device that asks for TLS.
pub fn asking_for_tls() -> AdbConfig {
    AdbConfig {
        authorisation: AdbAuth::Tls,
        ..AdbConfig::default()
    }
}

/// The identifier of an input of the TV set of these tests, by the number of its hardware: 2 to 5
/// are HDMI 1 to 4, 6 is composite.
pub fn input_id(hardware: u8) -> String {
    format!("com.sony.dtv.tvinput.external/.ExternalTvInputService/HW{hardware}")
}

/// What a TV set prints for its inputs.
const INPUTS: &str = include_str!("../../../adb-client/tests/data/query/inputs-sony-input.txt");

/// The names of the TV set's inputs by the answers there are: what the TV and the user call them,
/// without the one the user hid.
pub const ALL_ANSWERS: &str = "Console,HDMI 2 (Game),HDMI 4,AV";
pub const WITHOUT_THE_HELPER: &str = "Console,HDMI 2,HDMI 4,Composite";
pub const WITHOUT_THE_LABELS: &str = "HDMI 1 (ARC),HDMI 2 (Game),HDMI 3,HDMI 4,AV";
pub const OF_THE_SHELL_ALONE: &str = "HDMI 1,HDMI 2,HDMI 3,HDMI 4,Composite";
/// Only a label like `HDMI 3` tells a port, and the ports come first.
pub const OF_THE_HELPER_ALONE: &str = "HDMI 3,HDMI 4,HDMI 1 (ARC),HDMI 2 (Game),AV";

/// Makes the device a TV set whose shell tells its inputs, and on which the user named HDMI 1
/// `Console` and hid HDMI 3.
pub fn has_inputs(adb: &SimulatedAdb) {
    adb.set_command(inputs::QUERY.command, Script::output(INPUTS));
    user_set(adb, &[(2, "Console")], &[4]);
}

/// The TV set shows the input `id` from now on, or none: what its shell tells then. The inputs it
/// tells stay the same.
pub fn shows_input(adb: &SimulatedAdb, id: Option<&str>) {
    let shown = format!("inputId: {}\n", input_id(4));
    assert!(INPUTS.contains(&shown), "the session of the input shown");
    let output = match id {
        Some(id) => INPUTS.replace(&shown, &format!("inputId: {id}\n")),
        None => {
            let line = |line: &str| match line.trim_start().starts_with("mainSessionToken:") {
                true => "  mainSessionToken: null".to_owned(),
                false => line.to_owned(),
            };
            let lines: Vec<String> = INPUTS.lines().map(line).collect();
            lines.join("\n") + "\n"
        }
    };
    adb.set_command(inputs::QUERY.command, Script::output(output));
}

/// What the user set for the inputs of the TV set, by the number of their hardware.
pub fn user_set(adb: &SimulatedAdb, labels: &[(u8, &str)], hidden: &[u8]) {
    let id = |hardware: u8| input_id(hardware).replace('/', "%2F");
    let labels = labels
        .iter()
        .map(|(hardware, label)| format!("{},{}", id(*hardware), label.replace(' ', "%20")));
    let labels: Vec<String> = labels.collect();
    let hidden: Vec<String> = hidden.iter().map(|hardware| id(*hardware)).collect();
    let output = format!(
        "labels\n{}\nhidden\n{}\n",
        labels.join(":"),
        hidden.join(":")
    );
    adb.set_command(input_labels::QUERY.command, Script::output(output));
}

/// The helper of the TV set, with the apps `apps` by their names.
pub fn helper(apps: &[&str]) -> HelperConfig {
    let labels = ["HDMI 1 (ARC)", "HDMI 2 (Game)", "HDMI 3", "HDMI 4", "AV"];
    let mut inputs: Vec<HelperInput> = (2..)
        .zip(labels)
        .map(|(hardware, label)| HelperInput::hdmi(&input_id(hardware), label))
        .collect();
    // Composite.
    inputs[4].type_number = 1001;
    HelperConfig {
        apps: apps
            .iter()
            .map(|name| {
                let package = format!("com.example.{}", name.to_lowercase());
                HelperApp::new(&package, &format!("{package}.Main"), name)
            })
            .collect(),
        inputs,
        foreground: front_of(HOME),
        ..HelperConfig::default()
    }
}

/// The home screen of the TV set, which is in front unless a test says otherwise: the driver knows
/// it as one, so that the TV set is not asked which input it shows.
pub const HOME: &str = "com.google.android.tvlauncher";

/// The app `package` in front of the TV set in use.
pub fn front_of(package: &str) -> HelperForeground {
    HelperForeground::app(package, &format!("{package}.Main"))
}

/// The TV goes to standby, or is used again.
pub fn use_tv_set(adb: &SimulatedAdb, used: bool) {
    let front = front_of(HOME);
    adb.change_helper(if used { front } else { front.in_standby() });
}

/// How often the lists were read: the shell is asked once per reading what the user set for the
/// inputs. The inputs themselves are also asked for to learn which one the TV shows.
pub fn readings(record: &AdbRecord) -> usize {
    let asked =
        |stream: &&fake_tv::adb::StreamRecord| stream.command == input_labels::QUERY.command;
    record.streams.iter().filter(asked).count()
}

/// How often the shell was asked for the inputs beside the readings: for the input the TV shows.
pub fn looks_at_the_input(record: &AdbRecord) -> usize {
    let asked = |stream: &&fake_tv::adb::StreamRecord| stream.command == inputs::QUERY.command;
    record.streams.iter().filter(asked).count() - readings(record)
}

/// How often a helper was asked for something whose line starts with `request`, as `image` or
/// `artwork`.
pub fn requests(record: &AdbRecord, request: &str) -> usize {
    let is = |line: &&String| {
        let asked = line.split_once(' ').map(|(_, asked)| asked);
        asked.is_some_and(|asked| asked.split(' ').next() == Some(request))
    };
    record.helper_lines.iter().filter(is).count()
}

/// How often a helper was asked for `what`: a line of its protocol without its number.
pub fn asked(record: &AdbRecord, what: &str) -> usize {
    let is = |line: &&String| line.split_once(' ').is_some_and(|(_, asked)| asked == what);
    record.helper_lines.iter().filter(is).count()
}

/// `<names of the inputs>|<names of the apps>`, by commas.
pub fn text(lists: &Lists) -> String {
    let inputs: Vec<&str> = lists.inputs.iter().map(|i| i.name.as_str()).collect();
    let apps = lists.apps.source_list();
    format!("{}|{}", inputs.join(","), apps.join(","))
}

/// A driver with the registry of the TVs, a data directory, a scripted network with an accepting
/// TV at [`A`], and the simulated ADB device.
pub struct Running {
    pub driver: Driver,
    pub store: TvStore,
    pub hooks: TestHooks,
    pub devices: Devices,
    pub net: ScriptedNetwork,
    pub adb: SimulatedAdb,
    pub data: TestDir,
    _dir: TestDir,
}

impl Running {
    /// The TVs `tvs` on the network `net`, which reaches the device `config` as ADB when `reached`
    /// says so, else nobody; `data` is the data directory, possibly with something in it.
    pub async fn start(
        driver: Driver,
        data: TestDir,
        net: ScriptedNetwork,
        config: AdbConfig,
        reached: bool,
        tvs: Vec<Tv>,
    ) -> Self {
        let adb = SimulatedAdb::start(config).await;
        net.answer(A, Answer::Accept);
        if reached {
            net.scripted_adb().answer(AdbAnswer::Device(adb.port()));
        }
        let dir = TestDir::new();
        let (store, _) = TvStore::open(dir.path()).await.expect("a store");
        store.devices().replace(tvs).await.expect("stored");
        let hooks = TestHooks::default();
        let devices = Devices::start_with_data_dir(
            driver.handle.clone(),
            store.clone(),
            hooks.clone(),
            net.clone(),
            Some(data.path().to_path_buf()),
        );
        Self {
            driver,
            store,
            hooks,
            devices,
            net,
            adb,
            data,
            _dir: dir,
        }
    }

    /// One TV at [`A`] with ADB, whose device is `config`.
    pub async fn with(config: AdbConfig) -> Self {
        Self::with_tvs(config, vec![adb_tv(TV, A)]).await
    }

    /// The TVs `tvs`, whose ADB is the device `config`.
    pub async fn with_tvs(config: AdbConfig, tvs: Vec<Tv>) -> Self {
        let net = ScriptedNetwork::default();
        Self::start(
            Driver::start().await,
            TestDir::new(),
            net,
            config,
            true,
            tvs,
        )
        .await
    }

    /// One TV at [`A`] with ADB, where nobody listens until [`answer`](Self::answer).
    pub async fn unreachable(config: AdbConfig) -> Self {
        let net = ScriptedNetwork::default();
        let tvs = vec![adb_tv(TV, A)];
        Self::start(
            Driver::start().await,
            TestDir::new(),
            net,
            config,
            false,
            tvs,
        )
        .await
    }

    /// The simulated device answers from now on.
    pub fn answer(&self) {
        self.tries().answer(AdbAnswer::Device(self.adb.port()));
    }

    /// The driver's attempts to reach ADB.
    pub fn tries(&self) -> &ScriptedAdb {
        self.net.scripted_adb()
    }

    /// A Remote that uses the TV, once ADB is connected.
    pub async fn connected(&self) -> TestRemote {
        let remote = remote(&self.driver, &[TV]).await;
        self.tries().connected(1).await;
        remote
    }

    /// The TV reports on its session number `session` whether it is on, and the driver has read it.
    pub async fn report_power(&self, session: usize, on: bool) {
        let line = format!("{TV} report Some({on})");
        let count = || {
            let lines = self.hooks.viewed.lines();
            lines.iter().filter(|one| **one == line).count()
        };
        let before = count();
        self.net.session(session).report(|state| state.is_on = on);
        eventually(&line, || count() > before).await;
    }

    pub async fn send(&self, command: Command) -> Result<(), CommandError> {
        self.hooks.commands(TV).send(command).await
    }

    pub fn stored(&self) -> Tv {
        self.store.get(TV).expect("stored")
    }

    /// Whether the stored key of the TV is marked as not known to it.
    pub fn is_marked(&self) -> bool {
        self.stored().adb().is_some_and(Adb::needs_authorisation)
    }

    /// Changes the ADB member of the TV.
    pub async fn set_adb(&self, adb: Option<Adb>) {
        self.store
            .devices()
            .update(TV, |tv| tv.set_adb(adb))
            .await
            .expect("stored");
    }

    /// The lists of ADB the view of the TV `tv` was given, in order, as [`text`] has them.
    pub fn lists_of(&self, tv: &str) -> Vec<String> {
        let lines = self.hooks.viewed.lines();
        let start = format!("{tv} adb lists ");
        let lists = lines.iter().filter_map(|line| line.strip_prefix(&start));
        lists.map(str::to_owned).collect()
    }

    /// Waits until the last lists of ADB the view of [`TV`] was given are `lists`.
    pub async fn wait_lists(&self, lists: &str) {
        eventually(lists, || {
            self.lists_of(TV).last().map(String::as_str) == Some(lists)
        })
        .await;
    }

    /// Waits until what the simulated device saw satisfies `condition`; `what` names it.
    pub async fn wait_adb(&self, what: &str, condition: impl Fn(&AdbRecord) -> bool) {
        eventually(what, || condition(&self.adb.record())).await;
    }

    pub async fn stop(self) {
        self.devices.stop().await;
        self.driver.stop().await;
    }
}

/// Lets `duration` pass in steps short enough for a connection of ADB that is used in between: the
/// round trips of an idle connection are answered.
pub async fn pass_connected(duration: Duration) {
    const STEP: Duration = Duration::from_secs(5);
    let mut left = duration;
    while !left.is_zero() {
        let step = left.min(STEP);
        pass(step).await;
        tokio::time::sleep(Duration::from_millis(5)).await;
        left -= step;
    }
}

/// The file with the kept apps of the TV `tv` in the data directory `data`.
pub fn kept(data: &TestDir, tv: &str) -> PathBuf {
    adb::dir_of(data.path(), tv)
        .expect("a plain name")
        .join(file::FILE_NAME)
}

/// Keeps `text` as the apps of the TV.
pub fn keep(data: &TestDir, tv: &str, text: &str) {
    let file = kept(data, tv);
    std::fs::create_dir_all(file.parent().expect("a directory")).expect("a directory");
    std::fs::write(file, text).expect("kept");
}

/// "Open Netflix", with the link of the built-in app as its fallback.
pub fn open_netflix() -> Command {
    Command::Adb(AdbCommand::OpenApp {
        package: "com.netflix.ninja".to_owned(),
        activity: Some("com.netflix.ninja.MainActivity".to_owned()),
        fallback: "netflix://".to_owned(),
    })
}
