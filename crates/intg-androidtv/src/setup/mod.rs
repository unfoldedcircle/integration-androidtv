//! The setup of the driver on the SDK's standard device setup flow (the change setup-flow): the
//! search, the pairing as a conversation, the device page and the settings page of "Configure a
//! device" (the change voice-by-support), "pair again", the mark of a TV
//! that needs the user, the check of a backup, and the texts of all of it; the pairing of a
//! SHIELD's apps after the pairing and in the action "Pair the apps of a SHIELD" (the change
//! shield-apps, [`crate::shield::setup`]); the action "Set up ADB for a TV" of the advanced setup
//! (the change adb-features, [`crate::adb::setup`]).
//!
//! [`TvSetup`] is the driver's `DeviceSetup`; [`flow`] makes the SDK's flow of it (design D1).
//! The setup never stores and never talks to a device task: the SDK stores what it returns in
//! the store, and the registry follows the store's changes (D12).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

pub mod client_name;
pub mod device_page;
pub mod locales;
pub mod pairing;
pub mod search;
pub mod settings;
pub mod texts;

use std::path::PathBuf;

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
use crate::adb::setup as adb;
use crate::shield::setup::{Conversation, PAIR_SHIELD, is_shield};
use crate::store::{Attention, BackupProblem, Tv, check_backup};

/// The targets of the driver's own code, for the log level "debug for this driver only".
pub const DRIVER_TARGETS: [&str; 5] = [
    "intg_androidtv",
    "androidtv_remote",
    "google_cast",
    "shield_remote",
    "adb_client",
];

/// The setup of the driver: how a TV is found, paired and configured.
pub struct TvSetup<N = SetupNetwork> {
    network: N,
    texts: Catalog,
    client_name: Result<String, ClientNameError>,
    devices: DeviceStore<Tv>,
    /// Where the list of a SHIELD's apps is kept (design D4 of the change shield-apps).
    data_dir: Option<PathBuf>,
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
            data_dir: None,
        }
    }

    /// The same setup keeping the list of a SHIELD's apps it pairs in `data_dir`, where the
    /// keeper of the SHIELD reads it (design D4, D7 of the change shield-apps). Without one, the
    /// list is read at the SHIELD's first connection.
    #[must_use]
    pub fn with_data_dir(mut self, data_dir: impl Into<PathBuf>) -> Self {
        self.data_dir = Some(data_dir.into());
        self
    }

    /// The pairing of a SHIELD's apps with the client name `client_name`.
    pub(crate) fn shield<'a>(&'a self, client_name: &'a str) -> Conversation<'a, N> {
        Conversation {
            network: &self.network,
            texts: &self.texts,
            client_name,
            data_dir: self.data_dir.as_deref(),
        }
    }
}

impl<N: PairingNetwork> DeviceSetup for TvSetup<N> {
    type Device = Tv;
    type Found = Found;

    /// The device page, then the options page (design D7 of the change voice-by-support).
    const SETTINGS_PAGES: &'static [&'static str] = &[device_page::PAGE, settings::PAGE];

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

    /// The device page for a configured TV in every setup, so that the menu offers "configure"
    /// also without the advanced setup; the options page only in the advanced setup.
    fn settings_form(&self, page: &str, tv: &Tv, ctx: &SettingsContext) -> Option<Form> {
        match page {
            device_page::PAGE => device_page::form(&self.texts, tv, ctx),
            _ => settings::form(&self.texts, tv, ctx),
        }
    }

    /// The device page has nothing to answer: the TV stays as it is.
    async fn apply_settings(
        &self,
        page: &str,
        tv: Tv,
        input: &InputValues,
    ) -> Result<Tv, SetupError> {
        match page {
            device_page::PAGE => Ok(tv),
            _ => settings::apply(&self.texts, tv, input),
        }
    }

    fn attention(&self, tv: &Tv) -> Option<Text> {
        attention(&self.texts, tv)
    }

    /// "Pair again", "Pair the apps of a SHIELD" (design D8 of the change shield-apps), and in the
    /// advanced setup "Set up ADB for a TV" (design D11 of the change adb-features). The SDK leaves
    /// out an action that applies to no configured TV ([`Self::action_applies`]).
    fn menu_actions(&self) -> Vec<MenuAction> {
        vec![
            MenuAction::for_device(pairing::PAIR_AGAIN, self.texts.text(keys::MENU_PAIR_AGAIN)),
            MenuAction::for_device(PAIR_SHIELD, self.texts.text(keys::MENU_PAIR_SHIELD)),
            MenuAction::for_device(adb::SETUP_ADB, self.texts.text(keys::MENU_SETUP_ADB))
                .advanced(),
        ]
    }

    /// "Pair the apps of a SHIELD" applies only to the TVs that are SHIELDs, so the device page
    /// lists only those (design D8 of the change shield-apps); "Set up ADB for a TV" not to a TV
    /// that is too old for it (design D11 of the change adb-features); "Pair again" to every TV.
    fn action_applies(&self, action: &str, tv: &Tv) -> bool {
        match action {
            PAIR_SHIELD => is_shield(tv),
            adb::SETUP_ADB => adb::applies(tv),
            _ => true,
        }
    }

    async fn action(
        &self,
        ui: &mut SetupUi,
        action: &str,
        tv: Option<Tv>,
    ) -> Result<Option<Tv>, SetupError> {
        let client_name = || {
            let name = self.client_name.as_deref();
            name.map_err(|error| search::client_name_error(&self.texts, error))
        };
        match (action, tv) {
            (pairing::PAIR_AGAIN, Some(tv)) => pairing::pair_again(self, ui, tv).await.map(Some),
            (PAIR_SHIELD, Some(tv)) => self.shield(client_name()?).action(ui, tv).await,
            (adb::SETUP_ADB, Some(tv)) => {
                let conversation = adb::Conversation {
                    network: &self.network,
                    texts: &self.texts,
                    key_name: client_name::adb_key_name(client_name()?),
                };
                conversation.action(ui, tv).await.map(Some)
            }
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
    Some(texts.text(attention_key(tv.attention()?)))
}

/// The key of the text of a reason why a TV needs the user.
pub(crate) fn attention_key(attention: Attention) -> &'static str {
    match attention {
        Attention::NotPaired => keys::ATTENTION_NOT_PAIRED,
        Attention::PairingRejected => keys::ATTENTION_PAIR_AGAIN,
        Attention::ShieldNotPaired => keys::ATTENTION_SHIELD_PAIR_AGAIN,
        Attention::AdbNotAuthorised => keys::ATTENTION_ADB_NOT_AUTHORISED,
    }
}

/// Checks the TVs of a backup before they replace the configured TVs (design D11): every
/// stored pairing and every ADB key loads.
///
/// # Errors
///
/// `InvalidInput` that names the first TV whose pairing or ADB key does not load, by its name and
/// identifier and never with a value of the backup, and says which of the two it is.
pub fn check_restore(texts: &Catalog, tvs: &[Tv]) -> Result<(), SetupError> {
    check_backup(tvs).map_err(|refused| {
        warn!(error = %refused, "a backup is refused");
        let args = Args::new()
            .with("name", refused.name())
            .with("id", refused.id());
        let key = match refused.problem() {
            BackupProblem::AdbKeyDoesNotLoad => keys::RESTORE_ADB_KEY,
            BackupProblem::IdentityDoesNotLoad | BackupProblem::ShieldIdentityDoesNotLoad => {
                keys::RESTORE_IDENTITY
            }
        };
        SetupError::invalid_input(texts.format(key, &args))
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
    use crate::store::{Adb, StoredIdentity};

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

    /// Design D8 of the change shield-apps: the mark of a SHIELD that forgot the pairing of its
    /// apps, unless the TV is marked for its Android TV pairing.
    #[test]
    fn the_reason_of_a_shield_that_forgot_the_pairing_of_its_apps() {
        let texts = texts::catalog().expect("a catalog");
        let mut tv = paired("AABBCCDDEEFF", "Living room");
        let fingerprint = "00".repeat(32).parse().expect("a fingerprint");
        let mut pairing =
            crate::store::ShieldPairing::new("0123456789abcdef", "certificate", "key", fingerprint);
        tv.set_shield(Some(pairing.clone()));
        assert_eq!(attention(&texts, &tv), None);
        pairing.set_needs_pairing(true);
        tv.set_shield(Some(pairing));
        let reason = attention(&texts, &tv).expect("a reason");
        assert_eq!(
            reason.get("en"),
            Some("pair the apps of the SHIELD again: the SHIELD no longer knows the pairing")
        );
        assert_eq!(
            reason.get("de_DE"),
            Some("Apps des SHIELD erneut koppeln: Der SHIELD kennt die Kopplung nicht mehr")
        );
        tv.set_needs_pairing(true);
        let reason = attention(&texts, &tv).expect("a reason");
        assert_eq!(
            reason.get("en"),
            Some("pair again: the TV rejected the pairing")
        );
    }

    /// Design D12 of the change adb-features: the mark of a TV that does not know the ADB key.
    #[test]
    fn the_reason_of_a_tv_that_does_not_know_the_adb_key() {
        let texts = texts::catalog().expect("a catalog");
        let mut tv = paired("AABBCCDDEEFF", "Living room");
        tv.set_adb(Some(crate::store::Adb::new("key", 5555)));
        assert_eq!(attention(&texts, &tv), None);
        if let Some(adb) = tv.adb_mut() {
            adb.set_needs_authorisation(true);
        }
        let reason = attention(&texts, &tv).expect("a reason");
        assert_eq!(
            reason.get("en"),
            Some("set up ADB again: the TV no longer knows the key")
        );
        assert_eq!(
            reason.get("de_DE"),
            Some("ADB erneut einrichten: Der Fernseher kennt den Schlüssel nicht mehr")
        );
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
        assert!(message.contains("pairing"), "{message}");
        assert!(!message.contains("BEGIN"), "{message}");
        assert!(!message.contains("MIIEvQIBADANBg"), "{message}");
    }

    /// The pairing of the TV is fine: the message names the ADB key, and not a value of it.
    #[test]
    fn a_backup_with_a_broken_adb_key_is_refused_naming_the_key() {
        let texts = texts::catalog().expect("a catalog");
        let key = "-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBg\n-----END PRIVATE KEY-----\n";
        let mut broken = paired("0A1B2C3D4E05", "Bedroom");
        broken.set_adb(Some(Adb::new(key.to_owned(), 5555)));
        let error = check_restore(&texts, &[broken]).expect_err("refused");
        assert_eq!(error.kind(), SetupErrorKind::InvalidInput);
        assert_eq!(
            error.message().and_then(|m| m.get("en")),
            Some(
                "The ADB key of Bedroom (0A1B2C3D4E05) in the backup cannot be read. \
                 Nothing was restored. Use another backup."
            )
        );
    }
}
