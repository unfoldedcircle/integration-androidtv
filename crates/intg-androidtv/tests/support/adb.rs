//! The driver of the tests of ADB (the change adb-features): the registry of the TVs with a data
//! directory, a network scripted in memory with an accepting TV, and the simulated ADB device,
//! which the network's ADB connector reaches when the test says so.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use fake_tv::adb::{AdbAuth, AdbConfig, KeyAuth, SimulatedAdb};
use intg_androidtv::adb;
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

/// A driver with the registry of the TVs, a data directory, a scripted network with an accepting
/// TV at [`A`], and the simulated ADB device.
pub struct Running {
    pub driver: Driver,
    pub store: TvStore,
    pub hooks: TestHooks,
    devices: Devices,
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
