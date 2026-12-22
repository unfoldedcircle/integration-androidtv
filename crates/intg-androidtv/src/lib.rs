//! Android TV integration driver for the Unfolded Circle Remote.
//!
//! The driver speaks the Integration API to the Remote through the `ucr-integration` SDK. It
//! keeps the configured TVs ([`store`]), runs a task per TV that connects to it while a Remote
//! uses it ([`device`]), offers a media-player entity per TV ([`entities`]) with the device
//! profiles ([`profiles`]) and the app tables ([`apps`]), looks app names and icons up on the
//! internet for TVs with that option ([`metadata`](mod@metadata)), keeps the installed apps of a
//! TV ([`installed`]), which a SHIELD paired for them tells ([`shield`]), connects to the ADB
//! service of a TV that has it ([`adb`]), and sets TVs up on the SDK's standard setup flow
//! ([`setup`]).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

pub mod adb;
pub mod apps;
pub mod device;
pub mod driver_json;
pub mod entities;
pub mod installed;
pub mod metadata;
pub mod profiles;
pub mod setup;
pub mod shield;
pub mod store;
pub mod version;

use ucr_integration::{DriverMetadata, Error};

/// The `driver.json` of the build: the repository's, with the identifier and name the build was
/// given (`UC_DRIVER_ID`, `UC_DRIVER_NAME`), the same the packaging writes into the archive's copy.
/// The Remote takes the identifier and name from the running driver once it was installed
/// ([`driver_json`]).
pub const DRIVER_JSON: &str = include_str!(concat!(env!("OUT_DIR"), "/driver.json"));

/// The version of this build: the tag or the description of the commit when CI sets
/// `UC_VERSION`, else the version of `Cargo.toml`.
pub const VERSION: &str = env!("DRIVER_VERSION");

/// The metadata the driver presents to a Remote: `driver.json` with the version of the build.
///
/// # Errors
///
/// When the SDK cannot read `driver.json`.
pub fn metadata() -> Result<DriverMetadata, Error> {
    Ok(DriverMetadata::from_json(DRIVER_JSON)?.with_version(VERSION))
}

#[cfg(test)]
mod tests {
    use super::{VERSION, metadata};

    #[test]
    fn the_real_driver_json_is_read_with_the_build_version() {
        let metadata = metadata().expect("driver.json is valid for the SDK");
        assert_eq!(metadata.driver_id(), "androidtv");
        assert_eq!(metadata.version(), VERSION);
    }
}
