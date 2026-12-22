//! What the setup of M4 asks the store about the TVs (design D3 and D4 of the change
//! sdk-update): why a configured TV needs the user, for the SDK's `DeviceSetup::attention`, and
//! whether the TVs of a backup can be restored, for `DeviceSetup::check_restore`. Pure: no file
//! is read or written, and no text for the user is made here; the texts are M4's catalogs.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use super::record::Tv;

/// Why a configured TV needs the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Attention {
    /// No identity is stored: the TV was imported without usable files or restored from a
    /// backup without one. It is not connected until it is paired.
    NotPaired,
    /// The TV rejected its identity (the mark "needs pairing"): it has to be paired again.
    PairingRejected,
    /// The SHIELD no longer knows the pairing of its app service (the mark of the SHIELD
    /// pairing): its apps have to be paired again (design D8 of the change shield-apps).
    ShieldNotPaired,
    /// The TV does not know the driver's ADB key (the mark of ADB): ADB has to be set up again
    /// (design D12 of the change adb-features).
    AdbNotAuthorised,
}

impl Tv {
    /// Why the TV needs the user, from what its record holds; `None` for a TV that is fine.
    /// [`Attention::NotPaired`] takes precedence over the mark, both over the mark of the
    /// SHIELD pairing, and all of them over the mark of ADB. Without I/O.
    #[must_use]
    pub fn attention(&self) -> Option<Attention> {
        if self.identity().is_none() {
            Some(Attention::NotPaired)
        } else if self.needs_pairing() {
            Some(Attention::PairingRejected)
        } else if self
            .shield()
            .is_some_and(super::ShieldPairing::needs_pairing)
        {
            Some(Attention::ShieldNotPaired)
        } else if self.adb().is_some_and(super::Adb::needs_authorisation) {
            Some(Attention::AdbNotAuthorised)
        } else {
            None
        }
    }
}

/// What is wrong with a TV of a backup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum BackupProblem {
    /// Its identity is stored but cannot be loaded.
    IdentityDoesNotLoad,
    /// The identity of its SHIELD pairing is stored but cannot be loaded (design D9 of the
    /// change shield-apps).
    ShieldIdentityDoesNotLoad,
    /// Its ADB key is stored but cannot be loaded (design D13 of the change adb-features).
    AdbKeyDoesNotLoad,
}

/// A backup that cannot be restored: the TV and its problem.
///
/// It names the TV by its name and identifier and never quotes a value of the backup: a backup
/// can hold private keys. [`source`](std::error::Error::source) is the error of the protocol
/// crate the identity or the key is for, which names the part that failed and never quotes the
/// PEM text either.
#[derive(Debug)]
pub struct BackupRefused {
    id: String,
    name: String,
    problem: BackupProblem,
    source: Box<dyn std::error::Error + Send + Sync>,
}

impl BackupRefused {
    /// The identifier of the TV.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The name of the TV.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What is wrong with it.
    #[must_use]
    pub fn problem(&self) -> BackupProblem {
        self.problem
    }
}

impl std::fmt::Display for BackupRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.problem {
            BackupProblem::IdentityDoesNotLoad => write!(
                f,
                "the identity of the TV {} ({}) in the backup cannot be loaded",
                self.name, self.id
            ),
            BackupProblem::ShieldIdentityDoesNotLoad => write!(
                f,
                "the identity of the SHIELD pairing of the TV {} ({}) in the backup cannot be loaded",
                self.name, self.id
            ),
            BackupProblem::AdbKeyDoesNotLoad => write!(
                f,
                "the ADB key of the TV {} ({}) in the backup cannot be loaded",
                self.name, self.id
            ),
        }
    }
}

impl std::error::Error for BackupRefused {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&*self.source)
    }
}

/// Checks the TVs of a backup, as the record read them, before they replace the configured TVs:
/// every stored identity loads, that of a SHIELD pairing too, and every ADB key. A TV without an
/// identity passes; it is paired after the restore.
///
/// Values out of range are not refused: the record reads them as their defaults, as a backup of
/// another version of the driver requires, so the check never sees one.
///
/// # Errors
///
/// [`BackupRefused`] for the first TV, in the order of the backup, whose identity, SHIELD
/// identity or ADB key does not load.
pub fn check_backup(tvs: &[Tv]) -> Result<(), BackupRefused> {
    for tv in tvs {
        let refused = |problem, source: Box<dyn std::error::Error + Send + Sync>| BackupRefused {
            id: tv.id().to_owned(),
            name: tv.name().to_owned(),
            problem,
            source,
        };
        if let Some(Err(source)) = tv.identity().map(super::StoredIdentity::load) {
            return Err(refused(
                BackupProblem::IdentityDoesNotLoad,
                Box::new(source),
            ));
        }
        if let Some(Err(source)) = tv.shield().map(super::ShieldPairing::load) {
            return Err(refused(
                BackupProblem::ShieldIdentityDoesNotLoad,
                Box::new(source),
            ));
        }
        if let Some(Err(source)) = tv.adb().map(super::Adb::load) {
            return Err(refused(BackupProblem::AdbKeyDoesNotLoad, Box::new(source)));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use androidtv_remote::Identity;
    use serde_json::json;

    use super::super::StoredIdentity;
    use super::super::python::{Pem, import};
    use super::*;

    /// A PKCS#1 identity in the form the Python driver wrote, generated for the fixtures.
    const PKCS1_CERTIFICATE: &str =
        include_str!("../../tests/fixtures/python/v0.4-single/androidtv_remote_cert.pem");
    const PKCS1_KEY: &str =
        include_str!("../../tests/fixtures/python/v0.4-single/androidtv_remote_key.pem");

    fn pkcs1() -> StoredIdentity {
        StoredIdentity::new(PKCS1_CERTIFICATE.to_owned(), PKCS1_KEY.to_owned())
    }

    /// A PKCS#8 identity, as a pairing of this driver stores it, and its key.
    fn pkcs8() -> (StoredIdentity, String) {
        let generated = Identity::generate("test").expect("an identity");
        let key = generated.key_pem.clone();
        (
            StoredIdentity::new(generated.certificate_pem, generated.key_pem),
            key,
        )
    }

    fn tv(id: &str, identity: Option<StoredIdentity>, marked: bool) -> Tv {
        let mut tv = Tv::new(id);
        tv.set_name(format!("TV {id}"));
        tv.set_identity(identity);
        tv.set_needs_pairing(marked);
        tv
    }

    #[test]
    fn the_reason_a_tv_needs_the_user() {
        let table = [
            (None, false, Some(Attention::NotPaired)),
            (None, true, Some(Attention::NotPaired)),
            (Some(pkcs1()), true, Some(Attention::PairingRejected)),
            (Some(pkcs1()), false, None),
        ];
        for (identity, marked, expected) in table {
            let paired = identity.is_some();
            let tv = tv("A1", identity, marked);
            assert_eq!(
                tv.attention(),
                expected,
                "identity: {paired}, mark: {marked}"
            );
        }
    }

    /// The Python driver's `auth_error` becomes the mark at the import, and so the reason; a TV
    /// imported without its files is not paired. The stored mark reads the same.
    #[test]
    fn an_imported_or_stored_mark_is_a_rejected_pairing() {
        let config = br#"[{"id": "AABBCCDDEEFF", "name": "TV", "auth_error": true}]"#;
        let with_files = |name: &str| match name {
            "androidtv_remote_cert.pem" => Pem::Content(PKCS1_CERTIFICATE.as_bytes().to_vec()),
            "androidtv_remote_key.pem" => Pem::Content(PKCS1_KEY.as_bytes().to_vec()),
            _ => Pem::Absent,
        };
        let imported = import(config, with_files).expect("imported");
        assert_eq!(
            imported.tvs[0].attention(),
            Some(Attention::PairingRejected)
        );
        let imported = import(config, |_: &str| Pem::Absent).expect("imported");
        assert_eq!(imported.tvs[0].attention(), Some(Attention::NotPaired));

        let stored: Tv = serde_json::from_value(json!({
            "id": "A1",
            "needs_pairing": true,
            "identity": { "certificate": PKCS1_CERTIFICATE, "key": PKCS1_KEY },
        }))
        .expect("a TV");
        assert_eq!(stored.attention(), Some(Attention::PairingRejected));
    }

    #[test]
    fn a_backup_whose_identities_load_passes() {
        assert!(check_backup(&[]).is_ok());
        let tvs = [
            tv("A1", None, false),
            tv("A2", Some(pkcs1()), false),
            tv("A3", Some(pkcs8().0), true),
        ];
        assert!(check_backup(&tvs).is_ok());
    }

    #[test]
    fn an_identity_that_does_not_load_is_refused_by_the_tv() {
        // A key that does not belong to its certificate.
        let (_, key) = pkcs8();
        let broken = StoredIdentity::new(PKCS1_CERTIFICATE.to_owned(), key.clone());
        let tvs = [
            tv("A1", Some(pkcs1()), false),
            tv("A2", Some(broken), false),
            tv(
                "A3",
                Some(StoredIdentity::new(String::new(), String::new())),
                false,
            ),
        ];
        let refused = check_backup(&tvs).expect_err("refused");
        assert_eq!(refused.id(), "A2");
        assert_eq!(refused.name(), "TV A2");
        assert_eq!(refused.problem(), BackupProblem::IdentityDoesNotLoad);
        assert!(std::error::Error::source(&refused).is_some());

        // Neither the error nor its source quotes the key or the certificate.
        let texts = [
            refused.to_string(),
            format!("{refused:?}"),
            std::error::Error::source(&refused)
                .expect("a source")
                .to_string(),
        ];
        for text in texts {
            assert!(!text.contains("BEGIN"), "{text}");
            for line in key.lines().chain(PKCS1_CERTIFICATE.lines()) {
                if line.len() > 8 && !line.starts_with("-----") {
                    assert!(!text.contains(line), "a line of the PEM text in {text}");
                }
            }
        }
    }

    /// A SHIELD pairing as the SHIELD issues it, and its key.
    fn shield(marked: bool) -> (super::super::ShieldPairing, String) {
        let issued = fake_tv::shield::issue_identity();
        let identity = shield_remote::Identity::from_der(issued.private_key, issued.certificate)
            .expect("an identity");
        let key = identity.private_key_pem();
        let mut pairing = super::super::ShieldPairing::new(
            "0123456789abcdef",
            identity.certificate_pem(),
            key.clone(),
            shield_remote::Fingerprint([7; 32]),
        );
        pairing.set_needs_pairing(marked);
        (pairing, key)
    }

    /// The mark of the SHIELD pairing comes after the TV's own reasons (design D8 of the change
    /// shield-apps).
    #[test]
    fn a_shield_that_forgot_the_pairing_needs_the_user_after_the_tvs_own_reasons() {
        let table = [
            (None, false, Some(true), Some(Attention::NotPaired)),
            (
                Some(pkcs1()),
                true,
                Some(true),
                Some(Attention::PairingRejected),
            ),
            (
                Some(pkcs1()),
                false,
                Some(true),
                Some(Attention::ShieldNotPaired),
            ),
            (Some(pkcs1()), false, Some(false), None),
            (Some(pkcs1()), false, None, None),
        ];
        let (pairing, _) = shield(false);
        for (identity, marked, shield_marked, expected) in table {
            let mut tv = tv("A1", identity, marked);
            tv.set_shield(shield_marked.map(|marked| {
                let mut pairing = pairing.clone();
                pairing.set_needs_pairing(marked);
                pairing
            }));
            assert_eq!(
                tv.attention(),
                expected,
                "mark: {marked}, SHIELD mark: {shield_marked:?}"
            );
        }
    }

    #[test]
    fn a_backup_with_a_shield_pairing_that_loads_passes() {
        let mut with_shield = tv("A1", Some(pkcs1()), false);
        with_shield.set_shield(Some(shield(true).0));
        assert!(check_backup(&[with_shield]).is_ok());
    }

    /// A backup whose SHIELD key does not belong to its certificate is refused, and nothing of
    /// the key or the certificate is in the message.
    #[test]
    fn a_backup_whose_shield_key_does_not_load_is_refused_without_a_value_of_it() {
        let (good, _) = shield(false);
        let (other, other_key) = shield(false);
        let broken = super::super::ShieldPairing::new(
            "0123456789abcdef",
            serde_json::to_value(&good).expect("JSON")["certificate"]
                .as_str()
                .expect("a text")
                .to_owned(),
            other_key.clone(),
            good.fingerprint(),
        );
        assert!(broken.load().is_err());
        let mut fine = tv("A1", Some(pkcs1()), false);
        fine.set_shield(Some(other));
        let mut refused_tv = tv("A2", Some(pkcs1()), false);
        refused_tv.set_shield(Some(broken));
        let refused = check_backup(&[fine, refused_tv]).expect_err("refused");
        assert_eq!(refused.id(), "A2");
        assert_eq!(refused.problem(), BackupProblem::ShieldIdentityDoesNotLoad);
        let certificate = serde_json::to_value(&good).expect("JSON")["certificate"]
            .as_str()
            .expect("a text")
            .to_owned();
        let texts = [
            refused.to_string(),
            format!("{refused:?}"),
            std::error::Error::source(&refused)
                .expect("a source")
                .to_string(),
        ];
        for text in texts {
            assert!(!text.contains("BEGIN"), "{text}");
            assert!(!text.contains("0123456789abcdef"), "{text}");
            for line in other_key.lines().chain(certificate.lines()) {
                if line.len() > 8 && !line.starts_with("-----") {
                    assert!(!text.contains(line), "a line of the PEM text in {text}");
                }
            }
        }
        // The TV's own identity is checked first.
        let broken_own = StoredIdentity::new(PKCS1_CERTIFICATE.to_owned(), String::new());
        let mut both = tv("A3", Some(broken_own), false);
        both.set_shield(Some(shield(false).0));
        let refused = check_backup(&[both]).expect_err("refused");
        assert_eq!(refused.problem(), BackupProblem::IdentityDoesNotLoad);
    }

    fn adb(key: &str, marked: bool) -> super::super::Adb {
        let mut adb = super::super::Adb::new(key, 5555);
        adb.set_needs_authorisation(marked);
        adb
    }

    /// The mark of ADB comes last (design D12 of the change adb-features).
    #[test]
    fn a_tv_that_does_not_know_the_adb_key_needs_the_user_after_every_other_reason() {
        // (identity, mark, mark of the SHIELD pairing, mark of ADB, reason)
        let table = [
            (false, false, None, true, Some(Attention::NotPaired)),
            (true, true, None, true, Some(Attention::PairingRejected)),
            (
                true,
                false,
                Some(true),
                true,
                Some(Attention::ShieldNotPaired),
            ),
            (
                true,
                false,
                Some(false),
                true,
                Some(Attention::AdbNotAuthorised),
            ),
            (true, false, None, true, Some(Attention::AdbNotAuthorised)),
            (true, false, None, false, None),
        ];
        let (pairing, _) = shield(false);
        for (paired, marked, shield_marked, adb_marked, expected) in table {
            let mut tv = tv("A1", paired.then(pkcs1), marked);
            tv.set_shield(shield_marked.map(|marked| {
                let mut pairing = pairing.clone();
                pairing.set_needs_pairing(marked);
                pairing
            }));
            tv.set_adb(Some(adb("key", adb_marked)));
            assert_eq!(
                tv.attention(),
                expected,
                "mark: {marked}, SHIELD mark: {shield_marked:?}, ADB mark: {adb_marked}"
            );
        }
    }

    /// Spec `device-configuration` "What is stored for ADB": a backup whose ADB key does not load
    /// is refused, and nothing of the key is in the message.
    #[test]
    fn a_backup_whose_adb_key_does_not_load_is_refused_without_a_value_of_it() {
        let good = adb_client::Key::generate()
            .expect("an ADB key")
            .to_pkcs8_pem();
        let mut fine = tv("A1", Some(pkcs1()), false);
        fine.set_adb(Some(adb(&good, true)));
        assert!(check_backup(std::slice::from_ref(&fine)).is_ok());

        // Cut in the middle, without its frame, and a text that is no key at all.
        let lines: Vec<&str> = good.lines().collect();
        let cut = [&lines[..lines.len() / 2], &lines[lines.len() - 1..]]
            .concat()
            .join("\n");
        let unframed = lines[1..lines.len() - 1].join("\n");
        for broken in [cut.as_str(), unframed.as_str(), "secret-value"] {
            let mut refused_tv = tv("A2", Some(pkcs1()), false);
            refused_tv.set_adb(Some(adb(broken, false)));
            let refused = check_backup(&[fine.clone(), refused_tv]).expect_err("refused");
            assert_eq!((refused.id(), refused.name()), ("A2", "TV A2"));
            assert_eq!(refused.problem(), BackupProblem::AdbKeyDoesNotLoad);
            let texts = [
                refused.to_string(),
                format!("{refused:?}"),
                std::error::Error::source(&refused)
                    .expect("a source")
                    .to_string(),
            ];
            for text in texts {
                assert!(!text.contains("BEGIN"), "{text}");
                assert!(!text.contains("secret-value"), "{text}");
                for line in &lines[1..lines.len() - 1] {
                    assert!(!text.contains(line), "a line of the key in {text}");
                }
            }
        }
    }

    /// A value out of range is read as its default, so the check does not refuse it.
    #[test]
    fn a_value_out_of_range_is_read_as_its_default_and_passes() {
        let tv: Tv =
            serde_json::from_value(json!({ "id": "A1", "volume_step": 99 })).expect("a TV");
        assert_eq!(
            tv.options().volume_step(),
            super::super::DEFAULT_VOLUME_STEP
        );
        assert!(check_backup(&[tv]).is_ok());
    }
}
