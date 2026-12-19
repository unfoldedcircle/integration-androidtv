//! The driver of the tests of the SHIELD's apps (the change shield-apps): the registry of the
//! TVs with a data directory, a network scripted in memory with an accepting TV, and the
//! simulated SHIELD, which the network's SHIELD connector reaches over TLS.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::path::PathBuf;

use fake_tv::shield::{ShieldConfig, SimulatedShield};
use intg_androidtv::device::commands::{Command, CommandError};
use intg_androidtv::device::registry::Devices;
use intg_androidtv::shield::keeper;
use intg_androidtv::store::{Tv, TvStore};
use ucr_integration_testing::RemoteSimulator;

use super::devices::{Answer, Driver, ScriptedNetwork, TestHooks, remote, shield_pairing, tv};
use super::{TestDir, eventually};

pub const A: &str = "192.0.2.1";
pub const TV: &str = "0A1B2C3D4E01";
pub const OTHER: &str = "0A1B2C3D4E02";
pub const CLIENT: &str = "0123456789abcdef";

/// A driver with the registry of the TVs, a data directory, a scripted network with an accepting
/// TV at [`A`], and the simulated SHIELD.
pub struct Running {
    pub driver: Driver,
    pub store: TvStore,
    pub hooks: TestHooks,
    devices: Devices,
    pub net: ScriptedNetwork,
    pub shield: SimulatedShield,
    pub data: TestDir,
    _dir: TestDir,
}

impl Running {
    /// The TVs as made by `tvs` with the SHIELD, which the network reaches; `data` is the data
    /// directory, possibly with kept lists in it.
    pub async fn start(data: TestDir, tvs: impl FnOnce(&SimulatedShield) -> Vec<Tv>) -> Self {
        let shield = SimulatedShield::start(ShieldConfig::default()).await;
        let net = ScriptedNetwork::default();
        net.answer(A, Answer::Accept);
        net.shield_at(shield.port());
        let dir = TestDir::new();
        let (store, _) = TvStore::open(dir.path()).await.expect("a store");
        store.devices().replace(tvs(&shield)).await.expect("stored");
        let driver = Driver::start().await;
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
            shield,
            data,
            _dir: dir,
        }
    }

    /// One TV at [`A`], paired for the SHIELD's apps.
    pub async fn paired() -> Self {
        Self::start(TestDir::new(), |shield| vec![paired_tv(shield)]).await
    }

    /// A Remote that uses the TV.
    pub async fn use_tv(&self) -> RemoteSimulator {
        remote(&self.driver, &[TV]).await
    }

    /// The source lists the view was given, in order.
    pub fn lists(&self) -> Vec<String> {
        self.hooks
            .viewed
            .lines()
            .into_iter()
            .filter_map(|line| {
                line.strip_prefix(&format!("{TV} shield apps "))
                    .map(str::to_owned)
            })
            .collect()
    }

    pub async fn wait_list(&self, list: &str) {
        eventually(&format!("the list {list}"), || {
            self.lists().last().map(String::as_str) == Some(list)
        })
        .await;
    }

    pub fn kept(&self) -> PathBuf {
        keeper::dir_of(self.data.path(), TV)
            .expect("a plain name")
            .join(keeper::FILE_NAME)
    }

    pub async fn launch(&self, package: &str, fallback: Option<&str>) -> Result<(), CommandError> {
        let command = Command::LaunchShield {
            package: package.to_owned(),
            fallback: fallback.map(str::to_owned),
        };
        self.hooks.commands(TV).send(command).await
    }

    pub fn stored(&self) -> Tv {
        self.store.get(TV).expect("stored")
    }

    pub async fn stop(self) {
        self.devices.stop().await;
        self.driver.stop().await;
    }
}

pub fn paired_tv(shield: &SimulatedShield) -> Tv {
    let mut tv = tv(TV, A);
    tv.set_shield(Some(shield_pairing(shield, CLIENT)));
    tv
}

pub const BUILT_IN: &str = "Kodi,Netflix,YouTube";
