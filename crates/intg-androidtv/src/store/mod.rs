//! The configured TVs: the record of a TV, kept in the SDK's device store, and the one-time
//! import of the Python driver's configuration (the change `device-store`).
//!
//! [`TvStore::open`] runs once at the start: it opens the driver's own file `devices.json` in
//! the configuration directory, keeps a damaged one apart, or imports the Python driver's
//! configuration while the driver has never stored its own. Then the setup changes the TVs
//! through [`TvStore::devices`], and the connection of a TV changes its address, its mark and
//! its device information in place.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod aside;
mod checks;
mod python;
mod record;
#[cfg(test)]
pub(crate) mod testing;

use std::io;
use std::path::{Path, PathBuf};

use time::OffsetDateTime;
use tracing::{error, info, warn};
use ucr_integration::config::{ConfigError, ConfigStore, DeviceChanges, DeviceStore};

pub use checks::{Attention, BackupProblem, BackupRefused, check_backup};
pub(crate) use record::tenths;
pub use record::{
    Adb, AdbKeyError, CONNECT_WAIT_MS, Changed, DEFAULT_ADB_PORT, DEFAULT_CONNECT_WAIT_MS,
    DEFAULT_LONG_PRESS_MS, DEFAULT_RECONNECT_FACTOR_TENTHS, DEFAULT_RECONNECT_INITIAL_MS,
    DEFAULT_RECONNECT_MAX_MS, DEFAULT_VOLUME_STEP, IdentityError, LONG_PRESS_MS,
    MAX_SHIELD_CLIENT_ID, MAX_VERSION_CHARS, Options, RECONNECT_FACTOR_TENTHS,
    RECONNECT_INITIAL_MS, RECONNECT_MAX_MS, ShieldIdentityError, ShieldPairing, StoredIdentity, Tv,
    VOLUME_STEPS,
};

/// The driver's own file in the configuration directory.
pub const FILE_NAME: &str = "devices.json";

/// The configured TVs: the SDK's device store with the record [`Tv`].
///
/// Cheap to clone; the clones are the same list.
#[derive(Debug, Clone)]
pub struct TvStore {
    devices: DeviceStore<Tv>,
}

/// What [`TvStore::open`] found, for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Opened {
    /// The driver's own file, with this many TVs.
    Own {
        /// The number of TVs.
        tvs: usize,
    },
    /// The Python driver's configuration was imported and stored.
    Imported {
        /// The number of TVs.
        tvs: usize,
        /// The identifiers of the TVs without a usable identity, which need pairing.
        without_identity: Vec<String>,
    },
    /// The driver's own file could not be read and was kept apart under this name; the driver
    /// starts without TVs.
    SetAside {
        /// The name the file has now.
        file: PathBuf,
    },
    /// No TV: neither configuration exists, the Python driver's cannot be read, or the imported
    /// TVs could not be stored. The log says which.
    Empty,
}

/// The driver's own file can neither be read nor kept apart: the driver cannot start without
/// risking to overwrite it.
#[derive(Debug)]
pub struct StoreError {
    path: PathBuf,
    source: io::Error,
}

impl StoreError {
    /// The file that can neither be read nor kept apart.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the configuration {} can neither be read nor kept apart: {}",
            self.path.display(),
            self.source
        )
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

/// What a connection learned from the TV, for [`TvStore::complete_device_info`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceInfo {
    /// The manufacturer.
    pub manufacturer: String,
    /// The model.
    pub model: String,
}

impl TvStore {
    /// Opens the configured TVs in `config_dir` (design D5), once, before the integration is
    /// bound:
    ///
    /// - `devices.json` readable: its TVs, also when there are none.
    /// - `devices.json` damaged or unreadable: kept apart, an empty list stored, no TV.
    /// - `devices.json` absent and the Python driver's `config.json` there: its TVs imported
    ///   and stored in one write. Nothing is stored when it cannot be read or has no TV.
    /// - Neither: no TV, nothing stored.
    ///
    /// It also starts the deletion of each Python file once no stored TV uses it any more
    /// (design D14), for as long as the store exists.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when `devices.json` can neither be read nor renamed.
    pub async fn open(config_dir: &Path) -> Result<(TvStore, Opened), StoreError> {
        let path = config_dir.join(FILE_NAME);
        let file = ConfigStore::<Vec<Tv>>::at(&path);
        let (devices, opened) = match DeviceStore::with(file.clone()).await {
            Ok(devices) if own_file_exists(&path).await => {
                let tvs = devices.all().len();
                (devices, Opened::Own { tvs })
            }
            Ok(devices) => {
                let opened = import(config_dir, &devices).await;
                (devices, opened)
            }
            Err(damaged) => {
                warn!(error = %damaged, "the configuration of the driver cannot be read");
                set_aside(&path, file).await?
            }
        };
        tokio::spawn(python::delete_unused_files(
            config_dir.to_owned(),
            devices.clone(),
        ));
        Ok((TvStore { devices }, opened))
    }

    /// The SDK's device store, for the setup's `DeviceSetupFlow`.
    #[must_use]
    pub fn devices(&self) -> &DeviceStore<Tv> {
        &self.devices
    }

    /// The changes of the TVs: first an `Added` for each stored TV, then what changes.
    #[must_use]
    pub fn changes(&self) -> DeviceChanges<Tv> {
        self.devices.changes()
    }

    /// The TV with the identifier.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<Tv> {
        self.devices.get(id)
    }

    /// All TVs, in the order they were added.
    #[must_use]
    pub fn all(&self) -> Vec<Tv> {
        self.devices.all()
    }

    /// Stores the address of the TV, changed in place. Returns whether the TV is stored and
    /// its address changed; an unchanged address writes nothing.
    ///
    /// # Errors
    ///
    /// [`ConfigError`] when the file cannot be written; the TV is then as it was.
    pub async fn set_address(&self, id: &str, address: &str) -> Result<bool, ConfigError> {
        self.update(id, |tv| {
            if tv.address() == address {
                return false;
            }
            tv.set_address(address);
            true
        })
        .await
    }

    /// Sets the mark "needs pairing", but only if the stored identity is still `used`, the one
    /// the TV rejected (`None`: the TV had none). A TV paired again meanwhile keeps its new
    /// identity unmarked. Returns whether the mark was set now.
    ///
    /// # Errors
    ///
    /// [`ConfigError`] when the file cannot be written; the TV is then as it was.
    pub async fn mark_needs_pairing(
        &self,
        id: &str,
        used: Option<&StoredIdentity>,
    ) -> Result<bool, ConfigError> {
        self.update(id, |tv| {
            if tv.needs_pairing() || tv.identity() != used {
                return false;
            }
            tv.set_needs_pairing(true);
            true
        })
        .await
    }

    /// Removes the mark "needs pairing", but only if the stored identity is still `used`, the
    /// one the TV accepted. Returns whether the mark was removed now.
    ///
    /// # Errors
    ///
    /// [`ConfigError`] when the file cannot be written; the TV is then as it was.
    pub async fn clear_needs_pairing(
        &self,
        id: &str,
        used: &StoredIdentity,
    ) -> Result<bool, ConfigError> {
        self.update(id, |tv| {
            if !tv.needs_pairing() || tv.identity() != Some(used) {
                return false;
            }
            tv.set_needs_pairing(false);
            true
        })
        .await
    }

    /// Stores manufacturer and model the TV reported, only while the stored manufacturer is
    /// empty. Returns whether the TV changed.
    ///
    /// # Errors
    ///
    /// [`ConfigError`] when the file cannot be written; the TV is then as it was.
    pub async fn complete_device_info(
        &self,
        id: &str,
        info: DeviceInfo,
    ) -> Result<bool, ConfigError> {
        self.update(id, |tv| {
            if !tv.manufacturer().is_empty() {
                return false;
            }
            let before = tv.clone();
            tv.set_manufacturer(info.manufacturer);
            tv.set_model(info.model);
            *tv != before
        })
        .await
    }

    /// Stores whether the TV offers push-to-talk, as a connection learned it, whatever the stored
    /// manufacturer (design D17 of the change voice-assistant). Returns whether it changed; the
    /// same value writes nothing.
    ///
    /// # Errors
    ///
    /// [`ConfigError`] when the file cannot be written; the TV is then as it was.
    pub async fn set_push_to_talk(&self, id: &str, supports: bool) -> Result<bool, ConfigError> {
        self.update(id, |tv| {
            if tv.supports_push_to_talk() == supports {
                return false;
            }
            tv.set_supports_push_to_talk(supports);
            true
        })
        .await
    }

    /// Stores that the TV supports voice, as a connection reported it (design D1 of the change
    /// voice-by-support). It only adds support: a connection never removes it, only the reading
    /// after a pairing does. Returns whether it changed; a TV stored as supporting voice writes
    /// nothing.
    ///
    /// # Errors
    ///
    /// [`ConfigError`] when the file cannot be written; the TV is then as it was.
    pub async fn set_supports_voice(&self, id: &str) -> Result<bool, ConfigError> {
        self.update(id, |tv| {
            if tv.supports_voice() {
                return false;
            }
            tv.set_supports_voice(true);
            true
        })
        .await
    }

    /// Stores the versions the TV reported, of its Android TV Remote Service and of its Android
    /// (design D9 of the change voice-by-support). An empty version leaves the stored one; a
    /// version is cut as [`Tv::set_remote_service_version`] says. Returns whether the TV changed;
    /// the same versions write nothing.
    ///
    /// # Errors
    ///
    /// [`ConfigError`] when the file cannot be written; the TV is then as it was.
    pub async fn set_versions(
        &self,
        id: &str,
        remote_service_version: &str,
        os_version: &str,
    ) -> Result<bool, ConfigError> {
        self.update(id, |tv| {
            let before = tv.clone();
            if !remote_service_version.is_empty() {
                tv.set_remote_service_version(remote_service_version);
            }
            if !os_version.is_empty() {
                tv.set_os_version(os_version);
            }
            *tv != before
        })
        .await
    }

    /// Sets the mark that the SHIELD no longer knows the pairing of its app service, but only if
    /// the stored pairing is still `used`, the one the SHIELD did not know (design D2 of the
    /// change shield-apps). A TV paired again meanwhile keeps its new pairing unmarked. Returns
    /// whether the mark was set now.
    ///
    /// # Errors
    ///
    /// [`ConfigError`] when the file cannot be written; the TV is then as it was.
    pub async fn mark_shield_needs_pairing(
        &self,
        id: &str,
        used: &ShieldPairing,
    ) -> Result<bool, ConfigError> {
        self.update(id, |tv| match tv.shield_mut() {
            Some(shield) if shield.same_pairing(used) && !shield.needs_pairing() => {
                shield.set_needs_pairing(true);
                true
            }
            _ => false,
        })
        .await
    }

    /// Sets the mark that the TV does not know its ADB key, but only if the stored key is still
    /// that of `used`, the one the attempt was made with (design D2 of the change adb-features).
    /// A key stored meanwhile stays unmarked, and so does the same key that was set up again
    /// meanwhile: the TV took it after the attempt. Returns whether the mark was set now.
    ///
    /// # Errors
    ///
    /// [`ConfigError`] when the file cannot be written; the TV is then as it was.
    pub async fn mark_adb_needs_authorisation(
        &self,
        id: &str,
        used: &Adb,
    ) -> Result<bool, ConfigError> {
        self.update(id, |tv| match tv.adb_mut() {
            Some(adb) if adb.same_set_up(used) && !adb.needs_authorisation() => {
                adb.set_needs_authorisation(true);
                true
            }
            _ => false,
        })
        .await
    }

    /// Changes the TV in place as it is stored at that moment; `change` returns whether it
    /// changed anything. The SDK writes nothing when the list stays the same.
    async fn update(
        &self,
        id: &str,
        change: impl FnOnce(&mut Tv) -> bool,
    ) -> Result<bool, ConfigError> {
        let mut changed = false;
        self.devices.update(id, |tv| changed = change(tv)).await?;
        Ok(changed)
    }
}

/// Whether the driver's own file exists, after the store opened it without error: it was then
/// either read or not found. An error to tell counts as existing, so that nothing is imported.
async fn own_file_exists(path: &Path) -> bool {
    let path = path.to_owned();
    let exists = tokio::task::spawn_blocking(move || path.try_exists()).await;
    !matches!(exists, Ok(Ok(false)))
}

/// Keeps the damaged own file apart, stores an empty list, and opens it (design D7).
async fn set_aside(
    path: &Path,
    file: ConfigStore<Vec<Tv>>,
) -> Result<(DeviceStore<Tv>, Opened), StoreError> {
    let damaged = path.to_owned();
    let moved =
        tokio::task::spawn_blocking(move || aside::set_aside(&damaged, OffsetDateTime::now_utc()))
            .await
            .unwrap_or_else(|failed| {
                Err(aside::AsideError {
                    path: path.to_owned(),
                    source: io::Error::other(failed),
                })
            });
    let moved = match moved {
        Ok(moved) => moved,
        Err(failed) => {
            error!(error = %failed, "the driver stops: its configuration can neither be read nor kept apart");
            return Err(StoreError {
                path: failed.path,
                source: failed.source,
            });
        }
    };
    for removed in &moved.removed {
        info!(file = %removed.display(), "the oldest damaged configuration kept apart is removed");
    }
    for (file, kind) in &moved.not_removed {
        warn!(file = %file.display(), error = %kind, "a damaged configuration kept apart cannot be removed");
    }
    warn!(
        file = %moved.kept.display(),
        "the damaged configuration is kept apart: the driver starts without TVs"
    );
    // The next start finds a readable list: neither kept apart nor imported again.
    if let Err(failed) = file.store(&Vec::new()).await {
        error!(error = %failed, "an empty configuration cannot be stored");
    }
    let devices = DeviceStore::with(file).await.map_err(|failed| StoreError {
        path: path.to_owned(),
        source: io::Error::other(failed),
    })?;
    Ok((devices, Opened::SetAside { file: moved.kept }))
}

/// Imports the Python driver's configuration into the empty `devices` (design D5, D6).
async fn import(config_dir: &Path, devices: &DeviceStore<Tv>) -> Opened {
    let dir = config_dir.to_owned();
    let read = tokio::task::spawn_blocking(move || python::read(&dir)).await;
    let import = match read {
        Ok(None) => {
            info!("no configuration found: the driver waits for a setup");
            return Opened::Empty;
        }
        Ok(Some(Err(damaged))) => {
            python::log_damaged(&damaged);
            return Opened::Empty;
        }
        Ok(Some(Ok(import))) => import,
        Err(failed) => {
            error!(error = %failed, "the configuration of the Python driver cannot be read");
            return Opened::Empty;
        }
    };
    python::log_import(&import);
    if import.tvs.is_empty() {
        return Opened::Empty;
    }
    let tvs = import.tvs.len();
    let without_identity = import.report.without_identity;
    match devices.replace(import.tvs).await {
        Ok(()) => Opened::Imported {
            tvs,
            without_identity,
        },
        Err(failed) => {
            error!(
                error = %failed,
                "the imported TVs cannot be stored: the driver starts without them and imports again at the next start"
            );
            Opened::Empty
        }
    }
}

// The tests use the file modes of Unix, as on the Remote.
#[cfg(all(test, unix))]
mod tests;
