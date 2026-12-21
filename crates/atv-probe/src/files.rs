//! Loading and storing the client identities: the Android TV Remote identity, the identity a
//! SHIELD issues with its client identifier and the fingerprint of its certificate, and the ADB
//! key.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::io::Write;
use std::path::{Path, PathBuf};

use androidtv_remote::Identity;
use shield_remote::{Fingerprint, Identity as ShieldIdentity};

use crate::adb::Files as AdbFiles;
use crate::shield::Files as ShieldFiles;
use crate::{Error, IdentityFiles};

fn file_error(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::File {
        path: path.to_owned(),
        source,
    }
}

/// Loads the identity from the given files.
pub(crate) fn load(files: &IdentityFiles) -> Result<Identity, Error> {
    let cert = std::fs::read(&files.cert).map_err(file_error(&files.cert))?;
    let key = std::fs::read(&files.key).map_err(file_error(&files.key))?;
    Ok(Identity::from_pem(&cert, &key)?)
}

/// Loads the identity, or generates and stores one if neither file exists.
///
/// Returns whether the identity is new.
pub(crate) async fn load_or_generate(
    files: &IdentityFiles,
    client_name: &str,
) -> Result<(Identity, bool), Error> {
    if files.cert.exists() || files.key.exists() {
        return Ok((load(files)?, false));
    }
    let name = client_name.to_owned();
    let generated = tokio::task::spawn_blocking(move || Identity::generate(&name))
        .await
        .map_err(|e| Error::Input(format!("key generation was interrupted: {e}")))??;

    write_new(&files.key, generated.key_pem.as_bytes(), true)?;
    write_new(&files.cert, generated.certificate_pem.as_bytes(), false)?;
    Ok((generated.identity, true))
}

/// Creates `path` with `contents`; a private file is readable by its owner only.
fn write_new(path: &Path, contents: &[u8], private: bool) -> Result<(), Error> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut file = options.open(path).map_err(file_error(path))?;
    file.write_all(contents).map_err(file_error(path))
}

/// Deletes `path`; returns whether it existed.
fn remove(path: &Path) -> Result<bool, Error> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(file_error(path)(e)),
    }
}

/// Reads `path` as text; `None` if it does not exist.
fn read_text(path: &Path) -> Result<Option<String>, Error> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(file_error(path)(e)),
    }
}

/// Loads the identity a SHIELD issued; `None` if neither of its files exists.
pub(crate) fn load_shield(files: &ShieldFiles) -> Result<Option<ShieldIdentity>, Error> {
    let (key_path, cert_path) = (files.key(), files.cert());
    let (key, cert) = (read_text(&key_path)?, read_text(&cert_path)?);
    match (key, cert) {
        (None, None) => Ok(None),
        (Some(key), Some(cert)) => ShieldIdentity::from_pem(&key, &cert)
            .map(Some)
            // The error names no part of the key.
            .map_err(|e| Error::Input(format!("{}: {e}", key_path.display()))),
        (Some(_), None) | (None, Some(_)) => Err(Error::Input(format!(
            "only one of {} and {} exists; pair again",
            key_path.display(),
            cert_path.display()
        ))),
    }
}

/// Stores the identity a SHIELD issued and the fingerprint of the SHIELD's certificate, each in
/// a private file, in place of those stored before.
pub(crate) fn store_shield(
    files: &ShieldFiles,
    identity: &ShieldIdentity,
    fingerprint: Fingerprint,
) -> Result<(), Error> {
    std::fs::create_dir_all(&files.dir).map_err(file_error(&files.dir))?;
    let (key, cert, stored) = (files.key(), files.cert(), files.fingerprint());
    for path in [&key, &cert, &stored] {
        remove(path)?;
    }
    write_new(&key, identity.private_key_pem().as_bytes(), true)?;
    write_new(&cert, identity.certificate_pem().as_bytes(), true)?;
    write_new(&stored, format!("{fingerprint}\n").as_bytes(), true)
}

/// The fingerprint of the SHIELD's certificate stored at pairing, if there is one.
pub(crate) fn stored_fingerprint(files: &ShieldFiles) -> Result<Option<Fingerprint>, Error> {
    let path = files.fingerprint();
    let Some(text) = read_text(&path)? else {
        return Ok(None);
    };
    text.trim()
        .parse()
        .map(Some)
        .map_err(|e| Error::Input(format!("{}: {e}", path.display())))
}

/// Loads the client identifier of the SHIELD pairing, or creates and stores a new one. Returns
/// whether it is new.
///
/// The SHIELD keeps the certificate it issues under this identifier, and a new pairing under it
/// replaces the earlier one: it identifies this installation and is kept until it is deleted.
pub(crate) fn shield_client_id(files: &ShieldFiles) -> Result<(String, bool), Error> {
    let path = files.client_id();
    if let Some(text) = read_text(&path)? {
        let id = text.trim();
        if id.is_empty() {
            return Err(Error::Input(format!(
                "{}: no client identifier; delete the file",
                path.display()
            )));
        }
        return Ok((id.to_owned(), false));
    }
    let id = shield_remote::new_client_id().map_err(|e| Error::Input(e.to_string()))?;
    std::fs::create_dir_all(&files.dir).map_err(file_error(&files.dir))?;
    write_new(&path, format!("{id}\n").as_bytes(), true)?;
    Ok((id, true))
}

/// Deletes the identity a SHIELD issued and the stored fingerprint, and returns the files that
/// existed. The client identifier stays.
pub(crate) fn delete_shield(files: &ShieldFiles) -> Result<Vec<PathBuf>, Error> {
    let mut deleted = Vec::new();
    for path in [files.key(), files.cert(), files.fingerprint()] {
        if remove(&path)? {
            deleted.push(path);
        }
    }
    Ok(deleted)
}

/// Loads an ADB key (PEM, PKCS#8 or PKCS#1); `None` if the file does not exist.
pub(crate) fn load_adb_key(path: &Path) -> Result<Option<adb_client::Key>, Error> {
    let Some(text) = read_text(path)? else {
        return Ok(None);
    };
    adb_client::Key::from_pem(&text)
        .map(Some)
        // The error names no part of the file.
        .map_err(|e| Error::Adb(format!("{}: {e}", path.display())))
}

/// Stores a new ADB key at `path` in the directory of `files`, in a private file.
pub(crate) fn store_adb_key(
    files: &AdbFiles,
    path: &Path,
    key: &adb_client::Key,
) -> Result<(), Error> {
    std::fs::create_dir_all(&files.dir).map_err(file_error(&files.dir))?;
    write_new(path, key.to_pkcs8_pem().as_bytes(), true)
}

#[cfg(test)]
mod tests {
    use fake_tv::shield::issue_identity;
    use shield_remote::{Fingerprint, Identity as ShieldIdentity};

    use super::*;
    use crate::shield::tests::TestDir;

    fn issued() -> ShieldIdentity {
        let issued = issue_identity();
        ShieldIdentity::from_der(issued.private_key, issued.certificate).expect("an identity")
    }

    /// Only the owner may read or write the file.
    #[cfg(unix)]
    fn assert_private(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path)
            .expect("a file")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{}", path.display());
    }

    #[cfg(not(unix))]
    fn assert_private(_: &Path) {}

    #[test]
    fn the_shield_identity_is_stored_in_private_files_and_read_back() {
        let dir = TestDir::new();
        let files = dir.files();
        assert!(load_shield(&files).expect("nothing stored").is_none());
        assert_eq!(stored_fingerprint(&files).expect("nothing stored"), None);

        let identity = issued();
        let fingerprint = Fingerprint([1; 32]);
        store_shield(&files, &identity, fingerprint).expect("stored");
        for path in [files.key(), files.cert(), files.fingerprint()] {
            assert_private(&path);
        }
        let loaded = load_shield(&files).expect("readable").expect("stored");
        assert_eq!(loaded.private_key_pem(), identity.private_key_pem());
        assert_eq!(loaded.certificate_pem(), identity.certificate_pem());
        assert_eq!(
            stored_fingerprint(&files).expect("readable"),
            Some(fingerprint)
        );

        // A new pairing replaces both.
        let newer = issued();
        store_shield(&files, &newer, Fingerprint([2; 32])).expect("stored again");
        let loaded = load_shield(&files).expect("readable").expect("stored");
        assert_eq!(loaded.certificate_pem(), newer.certificate_pem());
        assert_eq!(
            stored_fingerprint(&files).expect("readable"),
            Some(Fingerprint([2; 32]))
        );
        assert_private(&files.key());
    }

    #[test]
    fn the_client_identifier_is_created_once_and_kept() {
        let dir = TestDir::new();
        let files = dir.files();
        let (id, new) = shield_client_id(&files).expect("created");
        assert!(new);
        assert_eq!(id.len(), 16);
        assert!(id.bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
        assert_private(&files.client_id());
        assert_eq!(shield_client_id(&files).expect("read"), (id, false));
    }

    #[test]
    fn unpair_deletes_the_identity_and_the_fingerprint_and_keeps_the_client_identifier() {
        let dir = TestDir::new();
        let files = dir.files();
        let (id, _) = shield_client_id(&files).expect("created");
        store_shield(&files, &issued(), Fingerprint([1; 32])).expect("stored");
        let deleted = delete_shield(&files).expect("deleted");
        assert_eq!(deleted, [files.key(), files.cert(), files.fingerprint()]);
        assert!(load_shield(&files).expect("nothing stored").is_none());
        assert_eq!(shield_client_id(&files).expect("kept"), (id, false));
        assert!(delete_shield(&files).expect("nothing to delete").is_empty());
    }

    #[test]
    fn half_an_identity_or_a_damaged_fingerprint_is_an_error() {
        let dir = TestDir::new();
        let files = dir.files();
        store_shield(&files, &issued(), Fingerprint([1; 32])).expect("stored");
        std::fs::remove_file(files.cert()).expect("removed");
        let error = load_shield(&files).expect_err("half an identity");
        assert!(error.to_string().starts_with("only one of"), "{error}");
        std::fs::write(files.fingerprint(), "not a fingerprint").expect("written");
        let error = stored_fingerprint(&files).expect_err("damaged");
        assert!(
            error.to_string().contains("64 hexadecimal digits"),
            "{error}"
        );
    }
}
