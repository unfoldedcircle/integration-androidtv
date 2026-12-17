//! What the setup of M4 asks the store about the TVs (design D3 and D4 of the change
//! sdk-update): why a configured TV needs the user, for the SDK's `DeviceSetup::attention`, and
//! whether the TVs of a backup can be restored, for `DeviceSetup::check_restore`. Pure: no file
//! is read or written, and no text for the user is made here; the texts are M4's catalogs.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use super::record::{IdentityError, Tv};

/// Why a configured TV needs the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Attention {
    /// No identity is stored: the TV was imported without usable files or restored from a
    /// backup without one. It is not connected until it is paired.
    NotPaired,
    /// The TV rejected its identity (the mark "needs pairing"): it has to be paired again.
    PairingRejected,
}

impl Tv {
    /// Why the TV needs the user, from what its record holds; `None` for a TV that is fine.
    /// [`Attention::NotPaired`] takes precedence over the mark. Without I/O.
    #[must_use]
    pub fn attention(&self) -> Option<Attention> {
        if self.identity().is_none() {
            Some(Attention::NotPaired)
        } else if self.needs_pairing() {
            Some(Attention::PairingRejected)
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
}

/// A backup that cannot be restored: the TV and its problem.
///
/// It names the TV by its name and identifier and never quotes a value of the backup: a backup
/// can hold private keys. [`source`](std::error::Error::source) is the protocol crate's error,
/// which names the part that failed and never quotes the PEM text either.
#[derive(Debug)]
pub struct BackupRefused {
    id: String,
    name: String,
    problem: BackupProblem,
    source: IdentityError,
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
        }
    }
}

impl std::error::Error for BackupRefused {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

/// Checks the TVs of a backup, as the record read them, before they replace the configured TVs:
/// every stored identity loads. A TV without an identity passes; it is paired after the restore.
///
/// Values out of range are not refused: the record reads them as their defaults, as a backup of
/// another version of the driver requires, so the check never sees one.
///
/// # Errors
///
/// [`BackupRefused`] for the first TV, in the order of the backup, whose identity does not load.
pub fn check_backup(tvs: &[Tv]) -> Result<(), BackupRefused> {
    for tv in tvs {
        if let Some(Err(source)) = tv.identity().map(super::StoredIdentity::load) {
            return Err(BackupRefused {
                id: tv.id().to_owned(),
                name: tv.name().to_owned(),
                problem: BackupProblem::IdentityDoesNotLoad,
                source,
            });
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
