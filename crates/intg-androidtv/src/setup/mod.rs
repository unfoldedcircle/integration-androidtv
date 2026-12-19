//! The setup of the driver on the SDK's standard device setup flow (the change setup-flow): the
//! search, the pairing as a conversation, the settings page, "pair again", the mark of a TV
//! that needs the user, the check of a backup, and the texts of all of it.
//!
//! [`TvSetup`] is the driver's `DeviceSetup`; [`flow`] makes the SDK's flow of it (design D1).
//! The setup never stores and never talks to a device task: the SDK stores what it returns in
//! the store, and the registry follows the store's changes (D12).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

pub mod client_name;
pub mod locales;
pub mod pairing;
pub mod search;
pub mod settings;
pub mod texts;

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

use tracing::warn;
use ucr_integration::Text;
use ucr_integration::config::DeviceStore;
use ucr_integration::i18n::{Args, Catalog};
use ucr_integration::logging::LogHandle;
use ucr_integration::setup::{
    Candidate, DeviceSetup, DeviceSetupFlow, Form, InputValues, MenuAction, Search,
    SettingsContext, SetupError, SetupUi,
};

use self::client_name::ClientNameError;
use self::search::{Found, PairingNetwork, SetupNetwork};
use self::texts::keys;
use crate::store::{Attention, Tv, check_backup};

/// The targets of the driver's own code, for the log level "debug for this driver only".
pub const DRIVER_TARGETS: [&str; 3] = ["intg_androidtv", "androidtv_remote", "google_cast"];

/// The setup of the driver: how a TV is found, paired and configured.
pub struct TvSetup<N = SetupNetwork> {
    network: N,
    texts: Catalog,
    client_name: Result<String, ClientNameError>,
    devices: DeviceStore<Tv>,
    /// The TVs that reported no voice support since the driver started (design D7).
    no_voice: Mutex<HashSet<String>>,
}

impl<N> std::fmt::Debug for TvSetup<N> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TvSetup")
            .field("client_name", &self.client_name)
            .finish_non_exhaustive()
    }
}

impl<N: PairingNetwork> TvSetup<N> {
    /// The setup on `network`, with the driver's catalog `texts`, the client name of the
    /// pairings (or why there is none, see [`client_name::from_system`]) and the configured
    /// TVs.
    pub fn new(
        network: N,
        texts: Catalog,
        client_name: Result<String, ClientNameError>,
        devices: DeviceStore<Tv>,
    ) -> Self {
        Self {
            network,
            texts,
            client_name,
            devices,
            no_voice: Mutex::new(HashSet::new()),
        }
    }
}

impl<N> TvSetup<N> {
    /// Records whether the TV reported voice support.
    fn voice_supported_is(&self, id: &str, supported: bool) {
        let mut no_voice = self.no_voice.lock().unwrap_or_else(PoisonError::into_inner);
        if supported {
            no_voice.remove(id);
        } else {
            no_voice.insert(id.to_owned());
        }
    }

    /// Whether the TV may support voice: it did not report the contrary since the start.
    fn voice_supported(&self, id: &str) -> bool {
        !self
            .no_voice
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(id)
    }
}

impl<N: PairingNetwork> DeviceSetup for TvSetup<N> {
    type Device = Tv;
    type Found = Found;

    async fn discover(&self, search: &Search) -> Result<Vec<Candidate<Found>>, SetupError> {
        let client_name = self.client_name.as_deref();
        let found = search::find(&self.network, &self.texts, client_name, search).await?;
        let candidates = found.into_iter();
        Ok(candidates
            .map(|tv| Candidate::new(tv.id, tv.label, tv.found))
            .collect())
    }

    async fn pair(&self, ui: &mut SetupUi, found: Found) -> Result<Tv, SetupError> {
        pairing::pair(self, ui, found).await
    }

    fn settings_form(&self, _page: &str, tv: &Tv, ctx: &SettingsContext) -> Option<Form> {
        settings::form(&self.texts, tv, self.voice_supported(tv.id()), ctx)
    }

    async fn apply_settings(
        &self,
        _page: &str,
        tv: Tv,
        input: &InputValues,
    ) -> Result<Tv, SetupError> {
        let voice_supported = self.voice_supported(tv.id());
        settings::apply(&self.texts, tv, input, voice_supported)
    }

    fn attention(&self, tv: &Tv) -> Option<Text> {
        attention(&self.texts, tv)
    }

    fn menu_actions(&self) -> Vec<MenuAction> {
        let label = self.texts.text(keys::MENU_PAIR_AGAIN);
        vec![MenuAction::for_device(pairing::PAIR_AGAIN, label)]
    }

    async fn action(
        &self,
        ui: &mut SetupUi,
        action: &str,
        tv: Option<Tv>,
    ) -> Result<Option<Tv>, SetupError> {
        match (action, tv) {
            (pairing::PAIR_AGAIN, Some(tv)) => pairing::pair_again(self, ui, tv).await.map(Some),
            _ => Err(SetupError::not_supported()),
        }
    }

    async fn check_restore(&self, tvs: &[Tv]) -> Result<(), SetupError> {
        check_restore(&self.texts, tvs)
    }

    fn merge(&self, before: Option<&Tv>, stored: &Tv, edited: Tv) -> Tv {
        Tv::merge(before, stored, edited)
    }
}

/// The reason a configured TV needs the user, for the device page (design D9).
#[must_use]
pub fn attention(texts: &Catalog, tv: &Tv) -> Option<Text> {
    match tv.attention()? {
        Attention::NotPaired => Some(texts.text(keys::ATTENTION_NOT_PAIRED)),
        Attention::PairingRejected => Some(texts.text(keys::ATTENTION_PAIR_AGAIN)),
        // Nothing sets the SHIELD pairing before the setup can pair one; its text on the device
        // page comes with that setup (task 6.4 of the change shield-apps).
        Attention::ShieldNotPaired => None,
    }
}

/// Checks the TVs of a backup before they replace the configured TVs (design D11): every
/// stored pairing loads.
///
/// # Errors
///
/// `InvalidInput` that names the first TV whose pairing does not load, by its name and
/// identifier and never with a value of the backup.
pub fn check_restore(texts: &Catalog, tvs: &[Tv]) -> Result<(), SetupError> {
    check_backup(tvs).map_err(|refused| {
        warn!(error = %refused, "a backup is refused");
        let args = Args::new()
            .with("name", refused.name())
            .with("id", refused.id());
        SetupError::invalid_input(texts.format(keys::RESTORE_IDENTITY, &args))
    })
}

/// The setup flow of the driver (design D1): the SDK's standard flow with several TVs, one per
/// setup, the address entry of the advanced setup, the driver's texts over the SDK's, and the
/// log level with the driver's targets.
pub fn flow<N: PairingNetwork>(setup: TvSetup<N>, log: LogHandle) -> DeviceSetupFlow<TvSetup<N>> {
    let texts = setup.texts.clone();
    let devices = setup.devices.clone();
    DeviceSetupFlow::new(setup, devices)
        .with_texts(&texts)
        .with_log_level(log.with_driver_targets(DRIVER_TARGETS))
}

#[cfg(test)]
mod tests {
    use androidtv_remote::Identity;
    use ucr_integration::setup::SetupErrorKind;

    use super::*;
    use crate::store::StoredIdentity;

    fn paired(id: &str, name: &str) -> Tv {
        let generated = Identity::generate("test").expect("an identity");
        let mut tv = Tv::new(id);
        tv.set_name(name);
        tv.set_identity(Some(StoredIdentity::new(
            generated.certificate_pem,
            generated.key_pem,
        )));
        tv
    }

    #[test]
    fn the_reason_of_a_tv_that_needs_the_user() {
        let texts = texts::catalog().expect("a catalog");
        let mut tv = paired("AABBCCDDEEFF", "Living room");
        assert_eq!(attention(&texts, &tv), None);
        tv.set_needs_pairing(true);
        let reason = attention(&texts, &tv).expect("a reason");
        assert_eq!(
            reason.get("en"),
            Some("pair again: the TV rejected the pairing")
        );
        assert_eq!(
            reason.get("pl_PL"),
            Some("sparuj ponownie: telewizor odrzucił parowanie")
        );
        let reason = attention(&texts, &Tv::new("AABBCCDDEEF0")).expect("a reason");
        assert_eq!(reason.get("en"), Some("not paired"));
    }

    #[test]
    fn a_backup_with_a_broken_pairing_is_refused_naming_the_tv_without_its_values() {
        let texts = texts::catalog().expect("a catalog");
        let good = paired("AABBCCDDEEFF", "Living room");
        assert!(check_restore(&texts, std::slice::from_ref(&good)).is_ok());
        let key = "-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBg\n-----END PRIVATE KEY-----\n";
        let certificate = good
            .identity()
            .map(|identity| serde_json::to_value(identity).expect("JSON"))
            .and_then(|value| value["certificate"].as_str().map(str::to_owned))
            .expect("a certificate");
        let mut broken = Tv::new("0A1B2C3D4E05");
        broken.set_name("Bedroom");
        broken.set_identity(Some(StoredIdentity::new(certificate, key.to_owned())));
        let error = check_restore(&texts, &[good, broken]).expect_err("refused");
        assert_eq!(error.kind(), SetupErrorKind::InvalidInput);
        let message = error
            .message()
            .and_then(|m| m.get("en"))
            .unwrap_or_default();
        assert!(message.contains("Bedroom"), "{message}");
        assert!(message.contains("0A1B2C3D4E05"), "{message}");
        assert!(!message.contains("BEGIN"), "{message}");
        assert!(!message.contains("MIIEvQIBADANBg"), "{message}");
    }
}
