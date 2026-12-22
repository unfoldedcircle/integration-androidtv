//! The one-time import of the Python driver's configuration (design D6 of the change
//! `device-store`), and the deletion of its files once no TV uses them any more (design D14).
//!
//! A pure part turns the bytes of `config.json` and of the PEM files into records and a report;
//! a thin part reads the files, read-only and with their bounds. The import writes, renames and
//! deletes nothing. A file is deleted only when no configured TV uses it any more, and only by
//! the names the Python driver gave them.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use serde_json::{Map, Value};
use tracing::{info, warn};
use ucr_integration::config::{DeviceChange, DeviceStore};

use super::record::{
    DEFAULT_VOLUME_STEP, Member, StoredIdentity, Tv, take_bool, take_text, take_volume_step,
};

/// The device list of the Python driver.
pub(crate) const CONFIG_JSON: &str = "config.json";
/// The most bytes of `config.json` that are read; a larger file is damaged. A TV takes about 330.
pub(crate) const MAX_CONFIG_JSON: u64 = 64 * 1024;
/// The most bytes of one PEM file that are read; a larger file gives no identity. A certificate
/// of a 2048-bit key takes about 1.1 KB, its key about 1.7 KB.
pub(crate) const MAX_PEM: u64 = 16 * 1024;
/// The certificate of the first single-device versions.
pub(crate) const SHARED_CERTIFICATE: &str = "androidtv_remote_cert.pem";
/// The key of the first single-device versions.
pub(crate) const SHARED_KEY: &str = "androidtv_remote_key.pem";

/// The certificate file of the TV `id`.
pub(crate) fn certificate_file(id: &str) -> String {
    format!("androidtv_{id}_remote_cert.pem")
}

/// The key file of the TV `id`.
pub(crate) fn key_file(id: &str) -> String {
    format!("androidtv_{id}_remote_key.pem")
}

/// Why `config.json` is not imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Damaged {
    /// It cannot be read.
    Unreadable(io::ErrorKind),
    /// It is larger than [`MAX_CONFIG_JSON`].
    TooLarge,
    /// It is not JSON; where the problem is, never what was found there.
    NotJson { line: usize, column: usize },
    /// It is JSON, but not an array.
    NotAnArray,
}

impl std::fmt::Display for Damaged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Damaged::Unreadable(kind) => write!(f, "it cannot be read ({kind})"),
            Damaged::TooLarge => write!(f, "it is larger than {MAX_CONFIG_JSON} bytes"),
            Damaged::NotJson { line, column } => {
                write!(f, "it is not JSON (line {line}, column {column})")
            }
            Damaged::NotAnArray => write!(f, "it is not a list"),
        }
    }
}

/// Why an element of the device list is left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LeftOut {
    /// It is not an object.
    NotAnObject,
    /// It has no `id`, or one that is not a text or is empty.
    NoId,
    /// Its `id` is the one of an element before it.
    IdTwice,
}

impl LeftOut {
    fn reason(self) -> &'static str {
        match self {
            LeftOut::NotAnObject => "not an object",
            LeftOut::NoId => "no identifier",
            LeftOut::IdTwice => "an identifier of an entry before it",
        }
    }
}

/// A PEM file as the import finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Pem {
    /// The file does not exist.
    Absent,
    /// The file exists, but cannot be read or is larger than [`MAX_PEM`].
    Unusable,
    /// The content of the file.
    Content(Vec<u8>),
}

impl Pem {
    fn exists(&self) -> bool {
        !matches!(self, Pem::Absent)
    }
}

/// What the import did, for the log: identifiers, positions and member names, never a value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Report {
    /// The identifiers of the imported TVs without a usable identity, in the order of the list.
    pub(crate) without_identity: Vec<String>,
    /// The elements left out: their position in the list, from 0, and why.
    pub(crate) left_out: Vec<(usize, LeftOut)>,
    /// The members that took their default: the identifier of the TV and the member's name.
    pub(crate) replaced: Vec<(String, &'static str)>,
    /// The PEM files that exist but could not be used: the file name and why.
    pub(crate) unusable_files: Vec<(String, &'static str)>,
}

/// The imported TVs with the report.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Import {
    pub(crate) tvs: Vec<Tv>,
    pub(crate) report: Report,
}

/// Imports the device list `config` of the Python driver. `pem` returns a PEM file of the
/// configuration directory by its name.
///
/// # Errors
///
/// [`Damaged`] when `config` is not JSON or not an array; nothing is imported then.
pub(crate) fn import(config: &[u8], mut pem: impl FnMut(&str) -> Pem) -> Result<Import, Damaged> {
    let value: Value = serde_json::from_slice(config).map_err(|error| Damaged::NotJson {
        line: error.line(),
        column: error.column(),
    })?;
    let Value::Array(elements) = value else {
        return Err(Damaged::NotAnArray);
    };

    let mut report = Report::default();
    let mut tvs: Vec<Tv> = Vec::new();
    for (position, element) in elements.into_iter().enumerate() {
        let Value::Object(mut object) = element else {
            report.left_out.push((position, LeftOut::NotAnObject));
            continue;
        };
        let id = match take_text(&mut object, "id") {
            Member::Valid(id) if !id.is_empty() => id,
            _ => {
                report.left_out.push((position, LeftOut::NoId));
                continue;
            }
        };
        if tvs.iter().any(|tv| tv.id() == id) {
            report.left_out.push((position, LeftOut::IdTwice));
            continue;
        }
        tvs.push(read_tv(id, &mut object, &mut report));
    }

    assign_identities(&mut tvs, &mut pem, &mut report);
    Ok(Import { tvs, report })
}

/// The TV of an element of the Python device list: each member with its type, a wrong type
/// takes the default. The members the import does not know, such as `backoff_max`, are the
/// Python driver's and are not kept.
fn read_tv(id: String, object: &mut Map<String, Value>, report: &mut Report) -> Tv {
    let mut tv = Tv::new(id);
    let mut invalid: Vec<&'static str> = Vec::new();
    if let Some(name) = text(object, "name", &mut invalid) {
        tv.set_name(name);
    }
    if let Some(address) = text(object, "address", &mut invalid) {
        tv.set_address(address);
    }
    if let Some(manufacturer) = text(object, "manufacturer", &mut invalid) {
        tv.set_manufacturer(manufacturer);
    }
    if let Some(model) = text(object, "model", &mut invalid) {
        tv.set_model(model);
    }
    tv.set_needs_pairing(flag(object, "auth_error", &mut invalid));
    let options = tv.options_mut();
    options.internet_metadata = flag(object, "use_external_metadata", &mut invalid);
    options.cast_media_info = flag(object, "use_chromecast", &mut invalid);
    options.cast_volume = flag(object, "use_chromecast_volume", &mut invalid);
    // The voice option on means supported: the Python driver turned it off for a TV that
    // reported no voice (design D3 of the change voice-by-support). No versions.
    let supports_voice = flag(object, "use_voice", &mut invalid);
    let step = take_volume_step(object, "volume_step");
    if step == Member::Invalid {
        invalid.push("volume_step");
    }
    options.set_volume_step(step.or(DEFAULT_VOLUME_STEP));
    tv.set_supports_voice(supports_voice);
    let id = tv.id();
    report
        .replaced
        .extend(invalid.into_iter().map(|name| (id.to_owned(), name)));
    tv
}

/// A text member, noted in `invalid` if it has another type.
fn text(
    object: &mut Map<String, Value>,
    name: &'static str,
    invalid: &mut Vec<&'static str>,
) -> Option<String> {
    match take_text(object, name) {
        Member::Valid(value) => Some(value),
        Member::Absent => None,
        Member::Invalid => {
            invalid.push(name);
            None
        }
    }
}

/// A boolean member, `false` if absent, noted in `invalid` if it has another type.
fn flag(
    object: &mut Map<String, Value>,
    name: &'static str,
    invalid: &mut Vec<&'static str>,
) -> bool {
    let member = take_bool(object, name);
    if member == Member::Invalid {
        invalid.push(name);
    }
    member.or(false)
}

/// The identities of the TVs (design D6 step 3): a TV's own pair of files, else, for the first
/// TV without its own pair, the shared pair of the single-device versions. A TV left without an
/// identity is marked as needing pairing. Each TV records the files of the Python driver that
/// belong to it, which are deleted when it is removed (design D14).
fn assign_identities(tvs: &mut [Tv], pem: &mut impl FnMut(&str) -> Pem, report: &mut Report) {
    let mut shared_taken = false;
    for tv in tvs.iter_mut() {
        let certificate_name = certificate_file(tv.id());
        let key_name = key_file(tv.id());
        let certificate = pem(&certificate_name);
        let key = pem(&key_name);
        let mut files: Vec<String> = Vec::new();
        if certificate.exists() {
            files.push(certificate_name.clone());
        }
        if key.exists() {
            files.push(key_name.clone());
        }

        let mut identity = None;
        if certificate.exists() && key.exists() {
            identity = load(&certificate_name, certificate, &key_name, key, report);
        } else if !shared_taken {
            let certificate = pem(SHARED_CERTIFICATE);
            let key = pem(SHARED_KEY);
            if certificate.exists() && key.exists() {
                shared_taken = true;
                files.extend([SHARED_CERTIFICATE.to_owned(), SHARED_KEY.to_owned()]);
                identity = load(SHARED_CERTIFICATE, certificate, SHARED_KEY, key, report);
            }
        }

        if identity.is_none() {
            tv.set_needs_pairing(true);
            report.without_identity.push(tv.id().to_owned());
        }
        tv.set_identity(identity);
        tv.set_python_files(files);
    }
}

/// The identity of a pair of PEM files, if the protocol crate accepts it.
fn load(
    certificate_name: &str,
    certificate: Pem,
    key_name: &str,
    key: Pem,
    report: &mut Report,
) -> Option<StoredIdentity> {
    let mut text = |name: &str, pem: Pem| match pem {
        Pem::Content(bytes) => match String::from_utf8(bytes) {
            Ok(text) => Some(text),
            Err(_) => {
                report.unusable_files.push((name.to_owned(), "not text"));
                None
            }
        },
        Pem::Absent | Pem::Unusable => None,
    };
    let certificate = text(certificate_name, certificate);
    let key = text(key_name, key);
    let identity = StoredIdentity::new(certificate?, key?);
    match identity.load() {
        Ok(_) => Some(identity),
        Err(_) => {
            // The error of the protocol crate names no content, but the pair is named here,
            // not the part: the TV is paired again either way.
            report
                .unusable_files
                .push((format!("{certificate_name}, {key_name}"), "not an identity"));
            None
        }
    }
}

/// `name` if it names a file in the configuration directory itself: no directory, no `..`.
/// The names of the identity files contain the identifier of a TV, which is not checked.
pub(crate) fn plain_file_name(name: &str) -> Option<&str> {
    let mut components = Path::new(name).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(file)), None) if file == name => Some(name),
        _ => None,
    }
}

/// A file read with a bound.
#[derive(Debug, PartialEq, Eq)]
enum Bounded {
    Content(Vec<u8>),
    TooLarge,
}

/// Reads at most `max` bytes of the file, read-only. `None` if it does not exist.
fn read_bounded(path: &Path, max: u64) -> io::Result<Option<Bounded>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut content = Vec::new();
    file.take(max + 1).read_to_end(&mut content)?;
    if content.len() as u64 > max {
        return Ok(Some(Bounded::TooLarge));
    }
    Ok(Some(Bounded::Content(content)))
}

/// Imports the Python driver's configuration in `dir`: `None` if there is no `config.json`.
/// Every file is opened read-only.
pub(crate) fn read(dir: &Path) -> Option<Result<Import, Damaged>> {
    let config = match read_bounded(&dir.join(CONFIG_JSON), MAX_CONFIG_JSON) {
        Ok(None) => return None,
        Ok(Some(Bounded::Content(config))) => config,
        Ok(Some(Bounded::TooLarge)) => return Some(Err(Damaged::TooLarge)),
        Err(error) => return Some(Err(Damaged::Unreadable(error.kind()))),
    };
    let mut unusable: Vec<(String, &'static str)> = Vec::new();
    let pem = |name: &str| {
        let Some(name) = plain_file_name(name) else {
            return Pem::Absent;
        };
        match read_bounded(&dir.join(name), MAX_PEM) {
            Ok(None) => Pem::Absent,
            Ok(Some(Bounded::Content(content))) => Pem::Content(content),
            Ok(Some(Bounded::TooLarge)) => {
                unusable.push((name.to_owned(), "larger than 16 KiB"));
                Pem::Unusable
            }
            Err(_) => {
                unusable.push((name.to_owned(), "cannot be read"));
                Pem::Unusable
            }
        }
    };
    let mut import = import(&config, pem);
    if let Ok(import) = &mut import {
        import.report.unusable_files.splice(0..0, unusable);
    }
    Some(import)
}

/// Logs the import: one line with the number of TVs and those without identity, one line per
/// element, member or file left out or replaced. Never a value or the content of a file.
pub(crate) fn log_import(import: &Import) {
    let report = &import.report;
    for (position, why) in &report.left_out {
        warn!(
            file = CONFIG_JSON,
            position,
            reason = why.reason(),
            "an entry of the Python driver's device list is left out"
        );
    }
    for (id, member) in &report.replaced {
        warn!(
            file = CONFIG_JSON,
            id,
            member,
            "a member of the Python driver's device list has a value that cannot be used: its default is taken"
        );
    }
    for (file, reason) in &report.unusable_files {
        warn!(
            file,
            reason, "an identity file of the Python driver cannot be used"
        );
    }
    info!(
        tvs = import.tvs.len(),
        without_identity = ?report.without_identity,
        "the configuration of the Python driver is imported"
    );
}

/// Logs why `config.json` is not imported.
pub(crate) fn log_damaged(damaged: &Damaged) {
    warn!(
        file = CONFIG_JSON,
        problem = %damaged,
        "the device list of the Python driver cannot be read: nothing is imported, the file is left as it is"
    );
}

/// Whether `name` is a name the Python driver gave an identity file: `androidtv_<id>_remote_cert.pem`,
/// `androidtv_<id>_remote_key.pem`, or one of the shared pair, in the directory itself.
fn is_identity_file_name(name: &str) -> bool {
    if plain_file_name(name).is_none() {
        return false;
    }
    if name == SHARED_CERTIFICATE || name == SHARED_KEY {
        return true;
    }
    let Some(rest) = name.strip_prefix("androidtv_") else {
        return false;
    };
    let id = rest
        .strip_suffix("_remote_cert.pem")
        .or_else(|| rest.strip_suffix("_remote_key.pem"));
    id.is_some_and(|id| !id.is_empty())
}

/// A file the deletion of design D14 touched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Deletion {
    /// The file was deleted.
    Deleted(String),
    /// The file is still there: its name and the kind of error.
    Failed(String, io::ErrorKind),
}

/// Deletes the file `name` of `dir`; a symbolic link is removed, not followed. A file that is
/// gone already is no deletion.
fn delete(dir: &Path, name: &str) -> Option<Deletion> {
    match fs::remove_file(dir.join(name)) {
        Ok(()) => Some(Deletion::Deleted(name.to_owned())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => Some(Deletion::Failed(name.to_owned(), error.kind())),
    }
}

/// Deletes the Python files no TV uses any more: the recorded names, as far as they are names
/// of the Python driver's identity files. A name from elsewhere, such as a restored backup, is
/// not touched.
pub(crate) fn delete_files_of(dir: &Path, names: &[String]) -> Vec<Deletion> {
    names
        .iter()
        .filter(|name| is_identity_file_name(name))
        .filter_map(|name| delete(dir, name))
        .collect()
}

/// Deletes `config.json` and every identity file of the Python driver's names in `dir`. No
/// other file is touched.
pub(crate) fn delete_all(dir: &Path) -> Vec<Deletion> {
    let mut deletions: Vec<Deletion> = delete(dir, CONFIG_JSON).into_iter().collect();
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            deletions.push(Deletion::Failed("androidtv_*.pem".to_owned(), error.kind()));
            return deletions;
        }
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_identity_file_name(name))
        .collect();
    names.sort();
    deletions.extend(names.iter().filter_map(|name| delete(dir, name)));
    deletions
}

/// Follows the stored TVs and deletes each Python file as soon as no stored TV uses it any more
/// (design D14): the files a removed TV recorded, and those a changed TV no longer records, such
/// as after a new pairing. When afterwards no stored TV records a file, `config.json` and the
/// remaining identity files of the Python driver's names go as well. Runs as long as the store.
pub(crate) async fn delete_unused_files(dir: PathBuf, devices: DeviceStore<Tv>) {
    let mut changes = devices.changes();
    while let Some(change) = changes.next().await {
        let (id, released): (String, Vec<String>) = match change {
            DeviceChange::Removed(tv) => (tv.id().to_owned(), tv.python_files().to_vec()),
            DeviceChange::Updated { old, new } => {
                let released = old
                    .python_files()
                    .iter()
                    .filter(|name| !new.python_files().contains(name))
                    .cloned()
                    .collect();
                (new.id().to_owned(), released)
            }
            _ => continue,
        };
        if released.is_empty() {
            continue;
        }
        let stored = devices.all();
        let in_use = |name: &String| stored.iter().any(|tv| tv.python_files().contains(name));
        let unused: Vec<String> = released.into_iter().filter(|name| !in_use(name)).collect();
        let none_left = stored.iter().all(|tv| tv.python_files().is_empty());
        let in_dir = dir.clone();
        let deleted = tokio::task::spawn_blocking(move || {
            let mut deletions = delete_files_of(&in_dir, &unused);
            if none_left {
                deletions.extend(delete_all(&in_dir));
            }
            deletions
        })
        .await;
        match deleted {
            Ok(deletions) => log_deletions(&id, &deletions),
            Err(error) => {
                warn!(id, %error, "the files of the Python driver could not be deleted");
            }
        }
    }
}

/// Logs what the deletion of design D14 did.
fn log_deletions(id: &str, deletions: &[Deletion]) {
    for deletion in deletions {
        match deletion {
            Deletion::Deleted(file) => {
                info!(
                    id,
                    file, "a file of the Python driver that no TV uses any more is deleted"
                );
            }
            Deletion::Failed(file, kind) => warn!(
                id,
                file,
                error = %kind,
                "a file of the Python driver cannot be deleted; it is left"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde_json::json;

    use super::*;
    use crate::store::Options;
    use crate::store::testing::{TestDir, capture_log};

    const CERTIFICATE: &str =
        include_str!("../../tests/fixtures/python/v0.4-single/androidtv_remote_cert.pem");
    const KEY: &str =
        include_str!("../../tests/fixtures/python/v0.4-single/androidtv_remote_key.pem");
    const OTHER_CERTIFICATE: &str = include_str!(
        "../../tests/fixtures/python/v0.7-cast/androidtv_0A1B2C3D4E04_remote_cert.pem"
    );
    const OTHER_KEY: &str =
        include_str!("../../tests/fixtures/python/v0.7-cast/androidtv_0A1B2C3D4E04_remote_key.pem");

    fn identity() -> StoredIdentity {
        StoredIdentity::new(CERTIFICATE.to_owned(), KEY.to_owned())
    }

    fn other_identity() -> StoredIdentity {
        StoredIdentity::new(OTHER_CERTIFICATE.to_owned(), OTHER_KEY.to_owned())
    }

    /// PEM files by name.
    fn files(entries: &[(&str, &str)]) -> HashMap<String, Vec<u8>> {
        entries
            .iter()
            .map(|(name, content)| ((*name).to_owned(), content.as_bytes().to_vec()))
            .collect()
    }

    fn run(config: &Value, pem: &HashMap<String, Vec<u8>>) -> Import {
        let config = serde_json::to_vec(config).expect("JSON");
        import(&config, |name| {
            pem.get(name)
                .map_or(Pem::Absent, |content| Pem::Content(content.clone()))
        })
        .expect("imported")
    }

    fn one(config: Value) -> (Tv, Report) {
        let import = run(&json!([config]), &HashMap::new());
        assert_eq!(import.tvs.len(), 1);
        (import.tvs[0].clone(), import.report)
    }

    #[test]
    fn the_spec_scenario_import_of_one_tv() {
        let config = br#"[{"id":"AABBCCDDEEFF","name":"TV","address":"192.168.1.20","manufacturer":"Google","model":"Chromecast HD","auth_error":false,"use_external_metadata":false,"use_chromecast":true,"use_chromecast_volume":false,"volume_step":5,"use_voice":true}]"#;
        let pem = files(&[
            ("androidtv_AABBCCDDEEFF_remote_cert.pem", CERTIFICATE),
            ("androidtv_AABBCCDDEEFF_remote_key.pem", KEY),
        ]);
        let import = import(config, |name| {
            pem.get(name)
                .map_or(Pem::Absent, |content| Pem::Content(content.clone()))
        })
        .expect("imported");
        assert_eq!(import.report, Report::default());
        let tv = &import.tvs[0];
        assert_eq!(tv.id(), "AABBCCDDEEFF");
        assert_eq!(tv.name(), "TV");
        assert_eq!(tv.address(), "192.168.1.20");
        assert_eq!(tv.manufacturer(), "Google");
        assert_eq!(tv.model(), "Chromecast HD");
        assert!(!tv.needs_pairing());
        let mut options = Options::default();
        options.cast_media_info = true;
        options.set_volume_step(5);
        assert_eq!(*tv.options(), options);
        // Stored as supporting voice, without versions (design D3 of the change
        // voice-by-support).
        assert!(tv.supports_voice());
        assert_eq!((tv.remote_service_version(), tv.os_version()), ("", ""));
        // The Python driver has no connection wait: the default (design D3 of the change
        // connect-wait).
        assert_eq!(tv.options().connect_wait_ms(), 1500);
        // Its reconnection delays were fixed in its code and never stored: the defaults
        // (design D4 of the change reconnect-policy).
        assert_eq!(tv.options().reconnect_initial_ms(), 500);
        assert_eq!(tv.options().reconnect_max_ms(), 5000);
        assert_eq!(tv.options().reconnect_factor_tenths(), 20);
        assert_eq!(tv.identity(), Some(&identity()));
        assert_eq!(
            tv.python_files(),
            [
                "androidtv_AABBCCDDEEFF_remote_cert.pem",
                "androidtv_AABBCCDDEEFF_remote_key.pem"
            ]
        );
    }

    #[test]
    fn each_historic_form_is_read_with_defaults_for_what_it_lacks() {
        // 0.4: id, name, address.
        let (tv, report) = one(json!({"id": "A1", "name": "TV", "address": "192.0.2.1"}));
        assert_eq!(
            (tv.name(), tv.address(), tv.manufacturer()),
            ("TV", "192.0.2.1", "")
        );
        assert_eq!(*tv.options(), Options::default());
        assert!(report.replaced.is_empty());

        // 0.5: + manufacturer, model, auth_error.
        let (tv, _) = one(json!({"id": "A1", "name": "TV", "address": "192.0.2.1",
            "manufacturer": "NVIDIA", "model": "SHIELD", "auth_error": true}));
        assert_eq!((tv.manufacturer(), tv.model()), ("NVIDIA", "SHIELD"));
        assert!(tv.needs_pairing());

        // 0.7: + use_chromecast, use_external_metadata.
        let (tv, _) = one(json!({"id": "A1", "name": "TV", "address": "192.0.2.1",
            "manufacturer": "Google", "model": "Chromecast HD", "auth_error": false,
            "use_external_metadata": true, "use_chromecast": true}));
        assert!(tv.options().cast_media_info && tv.options().internet_metadata);
        assert!(!tv.options().cast_volume && !tv.supports_voice());
        assert_eq!(tv.options().volume_step(), 10);

        // 0.7.3: + use_chromecast_volume, volume_step.
        let (tv, _) = one(json!({"id": "A1", "name": "TV", "address": "192.0.2.1",
            "use_chromecast_volume": true, "volume_step": 25}));
        assert!(tv.options().cast_volume);
        assert_eq!(tv.options().volume_step(), 25);

        // 0.8 to 0.10: + use_voice.
        let (tv, report) = one(json!({"id": "A1", "name": "TV", "address": "192.0.2.1",
            "manufacturer": "", "model": "", "auth_error": false, "use_external_metadata": false,
            "use_chromecast": false, "use_chromecast_volume": false, "volume_step": 10,
            "use_voice": true}));
        assert!(tv.supports_voice());
        // The Python driver never stored push-to-talk support: not offered until the next
        // connection (design D17 of the change voice-assistant).
        assert!(!tv.supports_push_to_talk());
        assert!(report.replaced.is_empty());
    }

    /// `use_voice` gives voice support: `true` supported; `false`, missing or not a boolean
    /// not, until a connection reports voice (design D3 of the change voice-by-support).
    #[test]
    fn use_voice_gives_voice_support() {
        let supports = |use_voice: Option<Value>| {
            let mut config = json!({"id": "A1", "name": "TV", "address": "192.0.2.1"});
            if let Some(use_voice) = use_voice {
                config["use_voice"] = use_voice;
            }
            one(config).0.supports_voice()
        };
        assert!(supports(Some(json!(true))));
        assert!(!supports(Some(json!(false))));
        assert!(!supports(None));
        assert!(!supports(Some(json!("true"))));
        assert!(!supports(Some(json!(1))));
    }

    #[test]
    fn unusable_elements_are_left_out_with_their_position() {
        let import = run(
            &json!([
                {"name": "No id"},
                {"id": "", "name": "Empty id"},
                {"id": 7},
                42,
                "text",
                {"id": "A1", "name": "First"},
                {"id": "A1", "name": "Second"},
                {"id": "A2"}
            ]),
            &HashMap::new(),
        );
        let ids: Vec<_> = import.tvs.iter().map(Tv::id).collect();
        assert_eq!(ids, ["A1", "A2"]);
        assert_eq!(import.tvs[0].name(), "First");
        // Without a name, the id.
        assert_eq!(import.tvs[1].name(), "A2");
        assert_eq!(
            import.report.left_out,
            [
                (0, LeftOut::NoId),
                (1, LeftOut::NoId),
                (2, LeftOut::NoId),
                (3, LeftOut::NotAnObject),
                (4, LeftOut::NotAnObject),
                (6, LeftOut::IdTwice),
            ]
        );
    }

    #[test]
    fn a_member_of_the_wrong_type_takes_its_default_and_is_reported() {
        let (tv, report) = one(json!({
            "id": "A1",
            "name": 1,
            "address": ["x"],
            "manufacturer": true,
            "model": {},
            "auth_error": "yes",
            "use_external_metadata": 1,
            "use_chromecast": "true",
            "use_chromecast_volume": 0,
            "volume_step": "5",
            "use_voice": "no",
        }));
        let mut expected = Tv::new("A1");
        // Without an identity, the TV needs pairing.
        expected.set_needs_pairing(true);
        assert_eq!(tv, expected);
        let members: Vec<_> = report.replaced.iter().map(|(_, member)| *member).collect();
        assert_eq!(
            members,
            [
                "name",
                "address",
                "manufacturer",
                "model",
                "auth_error",
                "use_external_metadata",
                "use_chromecast",
                "use_chromecast_volume",
                "use_voice",
                "volume_step",
            ]
        );
        assert!(report.replaced.iter().all(|(id, _)| id == "A1"));
    }

    #[test]
    fn the_volume_step_is_a_whole_number_from_1_to_50() {
        for (step, expected, replaced) in [
            (json!(5), 5, false),
            (json!(5.0), 5, false),
            (json!("5"), 10, true),
            (json!(0), 10, true),
            (json!(70), 10, true),
            (json!(5.5), 10, true),
            (json!(null), 10, false),
        ] {
            let (tv, report) = one(json!({"id": "A1", "volume_step": step}));
            assert_eq!(tv.options().volume_step(), expected, "{step}");
            assert_eq!(!report.replaced.is_empty(), replaced, "{step}");
        }
    }

    #[test]
    fn unknown_members_are_not_kept() {
        let (tv, report) = one(json!({"id": "A1", "backoff_max": 30, "backoff_factor": 1.5}));
        let written = serde_json::to_value(&tv).expect("JSON");
        assert_eq!(written.get("backoff_max"), None);
        assert_eq!(written.get("backoff_factor"), None);
        assert!(report.replaced.is_empty());
    }

    #[test]
    fn a_damaged_list_imports_nothing() {
        let damaged = |config: &[u8]| import(config, |_| Pem::Absent).expect_err("damaged");
        assert!(matches!(
            damaged(b"[{\"id\": \"A1\", \"na"),
            Damaged::NotJson { line: 1, .. }
        ));
        assert!(matches!(damaged(b"not json"), Damaged::NotJson { .. }));
        assert!(matches!(damaged(b""), Damaged::NotJson { .. }));
        assert_eq!(damaged(br#"{"id": "A1"}"#), Damaged::NotAnArray);
        assert_eq!(damaged(b"null"), Damaged::NotAnArray);
        let empty = import(b"[]", |_| Pem::Absent).expect("an empty list");
        assert!(empty.tvs.is_empty());
        assert_eq!(empty.report, Report::default());
    }

    #[test]
    fn the_own_pair_is_used() {
        let import = run(
            &json!([{"id": "A1"}]),
            &files(&[
                ("androidtv_A1_remote_cert.pem", CERTIFICATE),
                ("androidtv_A1_remote_key.pem", KEY),
            ]),
        );
        assert_eq!(import.tvs[0].identity(), Some(&identity()));
        assert!(!import.tvs[0].needs_pairing());
        assert!(import.report.without_identity.is_empty());
    }

    #[test]
    fn the_shared_pair_goes_to_a_single_tv() {
        let import = run(
            &json!([{"id": "A1"}]),
            &files(&[(SHARED_CERTIFICATE, CERTIFICATE), (SHARED_KEY, KEY)]),
        );
        assert_eq!(import.tvs[0].identity(), Some(&identity()));
        assert_eq!(
            import.tvs[0].python_files(),
            [SHARED_CERTIFICATE, SHARED_KEY]
        );
    }

    #[test]
    fn the_shared_pair_is_not_used_by_a_tv_with_its_own() {
        let import = run(
            &json!([{"id": "A1"}]),
            &files(&[
                ("androidtv_A1_remote_cert.pem", OTHER_CERTIFICATE),
                ("androidtv_A1_remote_key.pem", OTHER_KEY),
                (SHARED_CERTIFICATE, CERTIFICATE),
                (SHARED_KEY, KEY),
            ]),
        );
        assert_eq!(import.tvs[0].identity(), Some(&other_identity()));
        assert_eq!(
            import.tvs[0].python_files(),
            [
                "androidtv_A1_remote_cert.pem",
                "androidtv_A1_remote_key.pem"
            ]
        );
    }

    #[test]
    fn of_two_tvs_without_their_own_pair_only_the_first_gets_the_shared_one() {
        let import = run(
            &json!([{"id": "A1"}, {"id": "A2"}, {"id": "A3"}]),
            &files(&[
                ("androidtv_A1_remote_cert.pem", OTHER_CERTIFICATE),
                ("androidtv_A1_remote_key.pem", OTHER_KEY),
                (SHARED_CERTIFICATE, CERTIFICATE),
                (SHARED_KEY, KEY),
            ]),
        );
        assert_eq!(import.tvs[0].identity(), Some(&other_identity()));
        assert_eq!(import.tvs[1].identity(), Some(&identity()));
        assert_eq!(import.tvs[2].identity(), None);
        assert!(import.tvs[2].needs_pairing());
        assert_eq!(import.report.without_identity, ["A3"]);
    }

    #[test]
    fn a_pair_that_does_not_load_leaves_the_tv_without_identity_and_marked() {
        let broken = [
            // A missing key.
            files(&[("androidtv_A1_remote_cert.pem", CERTIFICATE)]),
            // An empty key.
            files(&[
                ("androidtv_A1_remote_cert.pem", CERTIFICATE),
                ("androidtv_A1_remote_key.pem", ""),
            ]),
            // A certificate without RSA key: a key where the certificate should be.
            files(&[
                ("androidtv_A1_remote_cert.pem", KEY),
                ("androidtv_A1_remote_key.pem", KEY),
            ]),
            // The key of another identity.
            files(&[
                ("androidtv_A1_remote_cert.pem", CERTIFICATE),
                ("androidtv_A1_remote_key.pem", OTHER_KEY),
            ]),
        ];
        for pem in broken {
            let import = run(&json!([{"id": "A1", "auth_error": false}]), &pem);
            let tv = &import.tvs[0];
            assert_eq!(tv.identity(), None);
            assert!(tv.needs_pairing());
            assert_eq!(import.report.without_identity, ["A1"]);
            // The files that exist belong to the TV.
            assert_eq!(tv.python_files().len(), pem.len());
        }
    }

    #[test]
    fn files_over_their_bound_are_not_read() {
        let dir = TestDir::new();
        let mut config = serde_json::to_vec(&json!([{"id": "A1"}])).expect("JSON");
        config.resize(usize::try_from(MAX_CONFIG_JSON).expect("small") + 1, b' ');
        dir.write(CONFIG_JSON, &config);
        assert_eq!(read(dir.path()), Some(Err(Damaged::TooLarge)));

        // Exactly the bound is read.
        config.truncate(usize::try_from(MAX_CONFIG_JSON).expect("small"));
        dir.write(CONFIG_JSON, &config);
        let import = read(dir.path()).expect("a file").expect("imported");
        assert_eq!(import.tvs.len(), 1);

        // A PEM file over its bound gives no identity.
        let mut key = KEY.as_bytes().to_vec();
        key.resize(usize::try_from(MAX_PEM).expect("small") + 1, b'\n');
        dir.write("androidtv_A1_remote_cert.pem", CERTIFICATE);
        dir.write("androidtv_A1_remote_key.pem", &key);
        let import = read(dir.path()).expect("a file").expect("imported");
        assert_eq!(import.tvs[0].identity(), None);
        assert_eq!(
            import.report.unusable_files,
            [(
                "androidtv_A1_remote_key.pem".to_owned(),
                "larger than 16 KiB"
            )]
        );

        // Within the bound it loads.
        dir.write("androidtv_A1_remote_key.pem", KEY);
        let import = read(dir.path()).expect("a file").expect("imported");
        assert_eq!(import.tvs[0].identity(), Some(&identity()));
    }

    #[test]
    fn a_missing_file_is_absent_not_an_error() {
        let dir = TestDir::new();
        assert_eq!(read(dir.path()), None);
        dir.write(CONFIG_JSON, r#"[{"id": "A1"}]"#);
        let import = read(dir.path()).expect("a file").expect("imported");
        assert_eq!(import.tvs[0].identity(), None);
        assert!(import.report.unusable_files.is_empty());
        assert!(import.tvs[0].python_files().is_empty());
        // Nothing was written.
        assert_eq!(dir.files(), [CONFIG_JSON]);
    }

    #[test]
    fn an_identifier_that_is_no_file_name_reads_no_file() {
        let dir = TestDir::new();
        let sub = dir.path().join("androidtv_x");
        std::fs::create_dir(&sub).expect("a directory");
        std::fs::write(sub.join("_remote_cert.pem"), CERTIFICATE).expect("written");
        std::fs::write(sub.join("_remote_key.pem"), KEY).expect("written");
        dir.write(CONFIG_JSON, r#"[{"id": "x/"}]"#);
        let import = read(dir.path()).expect("a file").expect("imported");
        assert_eq!(import.tvs[0].identity(), None);
        assert!(import.tvs[0].python_files().is_empty());
        assert_eq!(
            plain_file_name("androidtv_A1_remote_key.pem"),
            Some("androidtv_A1_remote_key.pem")
        );
        for name in ["", "..", "a/b", "/abs", "./a", "a/"] {
            assert_eq!(plain_file_name(name), None, "{name}");
        }
    }

    #[test]
    fn the_log_names_no_value_and_no_pem_text() {
        let dir = TestDir::new();
        dir.write(
            CONFIG_JSON,
            r#"[{"id": "A1", "name": ["secret-value"], "volume_step": "secret-value"}, {"id": "A2"}, {"x": "secret-value"}]"#,
        );
        dir.write("androidtv_A1_remote_cert.pem", CERTIFICATE);
        dir.write("androidtv_A1_remote_key.pem", OTHER_KEY);
        dir.write("androidtv_A2_remote_cert.pem", CERTIFICATE);
        dir.write("androidtv_A2_remote_key.pem", "");
        let ((), log) = capture_log(|| {
            let import = read(dir.path()).expect("a file").expect("imported");
            log_import(&import);
        });
        assert!(log.contains("A1") && log.contains("A2"), "{log}");
        assert!(
            log.contains("volume_step") && log.contains("position=2"),
            "{log}"
        );
        assert!(!log.contains("secret-value"), "{log}");
        assert!(!log.contains("BEGIN"), "{log}");

        // A truncated list, cut inside a value.
        dir.write(CONFIG_JSON, r#"[{"id": "A1", "name": "secret-value"#);
        let ((), log) = capture_log(|| {
            let damaged = read(dir.path()).expect("a file").expect_err("damaged");
            log_damaged(&damaged);
        });
        assert!(log.contains("line 1"), "{log}");
        assert!(!log.contains("secret-value"), "{log}");
        assert!(!log.contains("BEGIN"), "{log}");
    }
}
