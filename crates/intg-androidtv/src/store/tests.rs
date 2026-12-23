//! The unit tests of the store: the start of design D5, the API of D9, the deletion of D14.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use ucr_integration::config::DeviceChange;

use super::testing::{TestDir, capture_async_log};
use super::*;

const TV_JSON: &str = r#"[{"id": "0A1B2C3D4E01", "name": "Own TV"}]"#;
const PYTHON_JSON: &str = r#"[{"id": "AABBCCDDEEFF", "name": "Python TV"}]"#;

async fn open(dir: &TestDir) -> (TvStore, Opened) {
    TvStore::open(dir.path()).await.expect("opened")
}

fn read(dir: &TestDir, name: &str) -> String {
    fs::read_to_string(dir.path().join(name)).expect("a file")
}

/// Whether the test runs as a user that file modes do not stop, such as root.
fn modes_are_ignored(dir: &TestDir) -> bool {
    let probe = dir.path().join("probe");
    fs::write(&probe, "x").expect("a probe");
    let readonly = fs::Permissions::from_mode(0o000);
    fs::set_permissions(&probe, readonly).expect("mode");
    let ignored = fs::read(&probe).is_ok();
    fs::set_permissions(&probe, fs::Permissions::from_mode(0o600)).expect("mode");
    fs::remove_file(&probe).expect("removed");
    ignored
}

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("mode");
}

// The start (design D5).

#[tokio::test]
async fn a_readable_own_file_is_used_and_nothing_is_imported() {
    let dir = TestDir::new();
    dir.write(FILE_NAME, TV_JSON);
    dir.write(python::CONFIG_JSON, PYTHON_JSON);
    let (store, opened) = open(&dir).await;
    assert_eq!(opened, Opened::Own { tvs: 1 });
    assert_eq!(store.all()[0].id(), "0A1B2C3D4E01");
    assert_eq!(read(&dir, FILE_NAME), TV_JSON);
}

#[tokio::test]
async fn an_own_empty_list_beside_a_python_configuration_imports_nothing() {
    let dir = TestDir::new();
    dir.write(FILE_NAME, "[]");
    dir.write(python::CONFIG_JSON, PYTHON_JSON);
    let (store, opened) = open(&dir).await;
    assert_eq!(opened, Opened::Own { tvs: 0 });
    assert!(store.all().is_empty());
    assert_eq!(read(&dir, FILE_NAME), "[]");
    assert_eq!(read(&dir, python::CONFIG_JSON), PYTHON_JSON);
}

#[tokio::test]
async fn damaged_own_content_is_set_aside_and_an_empty_list_stored() {
    let dir = TestDir::new();
    dir.write(FILE_NAME, r#"[{"id": "0A1B2C3D4E01", "na"#);
    dir.write(python::CONFIG_JSON, PYTHON_JSON);
    let (store, opened) = open(&dir).await;
    let Opened::SetAside { file } = opened else {
        panic!("not set aside: {opened:?}");
    };
    assert!(
        file.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("devices.json.damaged-")),
        "{file:?}"
    );
    assert_eq!(
        fs::read_to_string(&file).expect("kept"),
        r#"[{"id": "0A1B2C3D4E01", "na"#
    );
    assert!(store.all().is_empty());
    assert_eq!(read(&dir, FILE_NAME), "[]");
    // The next start finds the empty list: nothing set aside, nothing imported.
    drop(store);
    let (_, opened) = open(&dir).await;
    assert_eq!(opened, Opened::Own { tvs: 0 });
    assert_eq!(dir.files().len(), 3);
}

#[tokio::test]
async fn an_own_file_that_cannot_be_read_is_set_aside() {
    let dir = TestDir::new();
    // A directory cannot be read as a file.
    fs::create_dir(dir.path().join(FILE_NAME)).expect("a directory");
    let (store, opened) = open(&dir).await;
    assert!(matches!(opened, Opened::SetAside { .. }), "{opened:?}");
    assert!(store.all().is_empty());
    assert_eq!(read(&dir, FILE_NAME), "[]");
}

#[tokio::test]
async fn an_own_file_that_can_neither_be_read_nor_renamed_stops_the_driver() {
    let dir = TestDir::new();
    if modes_are_ignored(&dir) {
        return;
    }
    dir.write(FILE_NAME, TV_JSON);
    let path = dir.path().join(FILE_NAME);
    set_mode(&path, 0o000);
    set_mode(dir.path(), 0o555);
    let error = TvStore::open(dir.path()).await.expect_err("no store");
    set_mode(dir.path(), 0o755);
    set_mode(&path, 0o600);
    assert_eq!(error.path(), path);
    assert!(error.to_string().contains("devices.json"), "{error}");
    assert_eq!(read(&dir, FILE_NAME), TV_JSON);
}

#[tokio::test]
async fn without_any_configuration_nothing_is_written() {
    let dir = TestDir::new();
    let log = capture_async_log();
    let (store, opened) = open(&dir).await;
    assert_eq!(opened, Opened::Empty);
    assert!(store.all().is_empty());
    assert!(dir.files().is_empty());
    assert!(
        log.text().contains("no configuration found"),
        "{}",
        log.text()
    );
}

#[tokio::test]
async fn a_python_configuration_is_imported_in_one_write() {
    let dir = TestDir::fixture("v0.10-voice");
    let (store, opened) = open(&dir).await;
    assert_eq!(
        opened,
        Opened::Imported {
            tvs: 2,
            without_identity: Vec::new()
        }
    );
    let stored: Vec<Tv> = serde_json::from_str(&read(&dir, FILE_NAME)).expect("stored TVs");
    assert_eq!(stored, store.all());
    let mode = fs::metadata(dir.path().join(FILE_NAME))
        .expect("stored")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[tokio::test]
async fn a_damaged_python_configuration_imports_nothing_and_writes_nothing() {
    let dir = TestDir::fixture("damaged");
    let before = dir.files();
    let config = read(&dir, python::CONFIG_JSON);
    let (_, opened) = open(&dir).await;
    assert_eq!(opened, Opened::Empty);
    assert_eq!(dir.files(), before);
    assert_eq!(read(&dir, python::CONFIG_JSON), config);
    // The next start tries again.
    let (_, opened) = open(&dir).await;
    assert_eq!(opened, Opened::Empty);
}

#[tokio::test]
async fn an_empty_python_list_stores_nothing() {
    let dir = TestDir::new();
    dir.write(python::CONFIG_JSON, "[]");
    let (_, opened) = open(&dir).await;
    assert_eq!(opened, Opened::Empty);
    assert_eq!(dir.files(), [python::CONFIG_JSON]);
}

#[tokio::test]
async fn a_failed_write_of_the_import_leaves_no_own_file() {
    let dir = TestDir::fixture("v0.4-single");
    if modes_are_ignored(&dir) {
        return;
    }
    let log = capture_async_log();
    set_mode(dir.path(), 0o555);
    let (store, opened) = open(&dir).await;
    set_mode(dir.path(), 0o755);
    assert_eq!(opened, Opened::Empty);
    assert!(store.all().is_empty());
    assert!(!dir.path().join(FILE_NAME).exists());
    assert!(
        log.text().contains("the imported TVs cannot be stored"),
        "{}",
        log.text()
    );
    // The next start imports.
    drop(store);
    let (_, opened) = open(&dir).await;
    assert!(
        matches!(opened, Opened::Imported { tvs: 1, .. }),
        "{opened:?}"
    );
}

// The API (design D9).

fn identity(name: &str) -> StoredIdentity {
    StoredIdentity::new(format!("certificate {name}"), format!("key {name}"))
}

/// A store with one TV paired with the identity `a`.
async fn store_with_a_tv(dir: &TestDir) -> TvStore {
    let (store, _) = open(dir).await;
    let mut tv = Tv::new("AABBCCDDEEFF");
    tv.set_address("192.0.2.1");
    tv.set_identity(Some(identity("a")));
    store.devices().replace(vec![tv]).await.expect("stored");
    store
}

fn modified(dir: &TestDir) -> std::time::SystemTime {
    fs::metadata(dir.path().join(FILE_NAME))
        .and_then(|metadata| metadata.modified())
        .expect("a time")
}

#[tokio::test]
async fn each_update_returns_false_for_an_unknown_id() {
    let dir = TestDir::new();
    let store = store_with_a_tv(&dir).await;
    let used = identity("a");
    assert!(!store.set_address("other", "192.0.2.9").await.expect("ok"));
    assert!(!store.mark_needs_pairing("other", None).await.expect("ok"));
    assert!(!store.clear_needs_pairing("other", &used).await.expect("ok"));
    let info = DeviceInfo::default();
    assert!(!store.complete_device_info("other", info).await.expect("ok"));
    assert_eq!(store.get("other"), None);
}

#[tokio::test]
async fn an_unchanged_value_writes_nothing() {
    let dir = TestDir::new();
    let store = store_with_a_tv(&dir).await;
    let before = modified(&dir);
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(
        !store
            .set_address("AABBCCDDEEFF", "192.0.2.1")
            .await
            .expect("ok")
    );
    let used = identity("a");
    assert!(
        !store
            .clear_needs_pairing("AABBCCDDEEFF", &used)
            .await
            .expect("ok")
    );
    assert_eq!(modified(&dir), before);

    assert!(
        store
            .set_address("AABBCCDDEEFF", "192.0.2.2")
            .await
            .expect("ok")
    );
    let changed = modified(&dir);
    assert_ne!(changed, before);
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(
        !store
            .set_address("AABBCCDDEEFF", "192.0.2.2")
            .await
            .expect("ok")
    );
    assert_eq!(modified(&dir), changed);
}

/// A SHIELD pairing with texts in place of the PEM; the store does not load it.
fn shield_pairing(client_id: &str) -> ShieldPairing {
    ShieldPairing::new(
        client_id,
        format!("certificate {client_id}"),
        format!("key {client_id}"),
        shield_remote::Fingerprint([1; 32]),
    )
}

/// The mark of ADB is set only on the key that was used (design D2 of the change adb-features),
/// and once.
#[tokio::test]
async fn the_adb_mark_follows_only_the_key_that_was_used() {
    const TV: &str = "AABBCCDDEEFF";
    let dir = TestDir::new();
    let store = store_with_a_tv(&dir).await;
    let (a, b) = (Adb::new("key a", 5555), Adb::new("key b", 5555));
    let marked = |store: &TvStore| {
        let tv = store.get(TV).expect("a TV");
        tv.adb().map(Adb::needs_authorisation)
    };
    let mark = async |id: &str, used: &Adb| {
        store
            .mark_adb_needs_authorisation(id, used)
            .await
            .expect("ok")
    };
    // A TV without ADB is not changed.
    assert!(!mark(TV, &a).await);
    assert_eq!(marked(&store), None);

    store
        .devices()
        .update(TV, |tv| tv.set_adb(Some(b.clone())))
        .await
        .expect("stored");
    // The attempt used another key than the one stored meanwhile.
    assert!(!mark(TV, &a).await);
    assert_eq!(marked(&store), Some(false));
    assert!(mark(TV, &b).await);
    assert_eq!(marked(&store), Some(true));
    // Twice is no change; an unknown TV neither.
    assert!(!mark(TV, &b).await);
    assert!(!mark("0A1B2C3D4E5F", &b).await);
    // The TV's own mark is not touched.
    assert!(!store.get(TV).expect("a TV").needs_pairing());

    // Set up again with the same key: an attempt from before it says nothing of it any more.
    let again = b.set_up_again(5555);
    store
        .devices()
        .update(TV, |tv| tv.set_adb(Some(again.clone())))
        .await
        .expect("stored");
    assert!(!mark(TV, &b).await);
    assert_eq!(marked(&store), Some(false));
    assert!(mark(TV, &again).await);
}

/// The mark of a SHIELD pairing is set only on the pairing that was used (design D2 of the
/// change shield-apps), and once.
#[tokio::test]
async fn the_shield_mark_follows_only_the_pairing_that_was_used() {
    let dir = TestDir::new();
    let store = store_with_a_tv(&dir).await;
    let (a, b) = (shield_pairing("a1"), shield_pairing("b2"));
    let shield_marked = |store: &TvStore| {
        store
            .get("AABBCCDDEEFF")
            .expect("a TV")
            .shield()
            .map(ShieldPairing::needs_pairing)
    };
    // A TV without a SHIELD pairing is not changed.
    assert!(
        !store
            .mark_shield_needs_pairing("AABBCCDDEEFF", &a)
            .await
            .expect("ok")
    );
    assert_eq!(shield_marked(&store), None);

    store
        .devices()
        .update("AABBCCDDEEFF", |tv| tv.set_shield(Some(a.clone())))
        .await
        .expect("stored");
    // Another pairing than the stored one is not marked.
    assert!(
        !store
            .mark_shield_needs_pairing("AABBCCDDEEFF", &b)
            .await
            .expect("ok")
    );
    assert_eq!(shield_marked(&store), Some(false));
    assert!(
        store
            .mark_shield_needs_pairing("AABBCCDDEEFF", &a)
            .await
            .expect("ok")
    );
    assert_eq!(shield_marked(&store), Some(true));
    // Twice is no change; an unknown TV neither.
    assert!(
        !store
            .mark_shield_needs_pairing("AABBCCDDEEFF", &a)
            .await
            .expect("ok")
    );
    assert!(
        !store
            .mark_shield_needs_pairing("0A1B2C3D4E5F", &a)
            .await
            .expect("ok")
    );
    // The TV's own mark is not touched.
    assert!(!store.get("AABBCCDDEEFF").expect("a TV").needs_pairing());
}

#[tokio::test]
async fn the_mark_follows_only_the_identity_that_was_used() {
    let dir = TestDir::new();
    let store = store_with_a_tv(&dir).await;
    let (a, b) = (identity("a"), identity("b"));

    // An identity that is no longer stored changes nothing.
    assert!(
        !store
            .mark_needs_pairing("AABBCCDDEEFF", Some(&b))
            .await
            .expect("ok")
    );
    assert!(
        !store
            .mark_needs_pairing("AABBCCDDEEFF", None)
            .await
            .expect("ok")
    );
    assert!(!store.get("AABBCCDDEEFF").expect("a TV").needs_pairing());

    assert!(
        store
            .mark_needs_pairing("AABBCCDDEEFF", Some(&a))
            .await
            .expect("ok")
    );
    assert!(store.get("AABBCCDDEEFF").expect("a TV").needs_pairing());
    // Twice is no change.
    assert!(
        !store
            .mark_needs_pairing("AABBCCDDEEFF", Some(&a))
            .await
            .expect("ok")
    );

    assert!(
        !store
            .clear_needs_pairing("AABBCCDDEEFF", &b)
            .await
            .expect("ok")
    );
    assert!(store.get("AABBCCDDEEFF").expect("a TV").needs_pairing());
    assert!(
        store
            .clear_needs_pairing("AABBCCDDEEFF", &a)
            .await
            .expect("ok")
    );
    assert!(!store.get("AABBCCDDEEFF").expect("a TV").needs_pairing());

    // A TV without identity is marked with `None`.
    store
        .devices()
        .update("AABBCCDDEEFF", |tv| tv.set_identity(None))
        .await
        .expect("ok");
    assert!(
        !store
            .mark_needs_pairing("AABBCCDDEEFF", Some(&a))
            .await
            .expect("ok")
    );
    assert!(
        store
            .mark_needs_pairing("AABBCCDDEEFF", None)
            .await
            .expect("ok")
    );
}

#[tokio::test]
async fn device_info_is_completed_only_while_the_manufacturer_is_empty() {
    let dir = TestDir::new();
    let store = store_with_a_tv(&dir).await;
    let info = |manufacturer: &str| DeviceInfo {
        manufacturer: manufacturer.to_owned(),
        model: "Model".to_owned(),
    };
    assert!(
        store
            .complete_device_info("AABBCCDDEEFF", info("Google"))
            .await
            .expect("ok")
    );
    let tv = store.get("AABBCCDDEEFF").expect("a TV");
    assert_eq!((tv.manufacturer(), tv.model()), ("Google", "Model"));
    // Once a manufacturer is stored, nothing.
    assert!(
        !store
            .complete_device_info("AABBCCDDEEFF", info("NVIDIA"))
            .await
            .expect("ok")
    );
    assert_eq!(
        store.get("AABBCCDDEEFF").expect("a TV").manufacturer(),
        "Google"
    );
    // Voice support is not device information of this kind: it stays as it is.
    assert!(!store.get("AABBCCDDEEFF").expect("a TV").supports_voice());
}

#[tokio::test]
async fn an_update_keeps_what_another_clone_stored_meanwhile() {
    let dir = TestDir::new();
    let store = store_with_a_tv(&dir).await;
    let setup = store.clone();
    setup
        .devices()
        .update("AABBCCDDEEFF", |tv| tv.set_name("Living room"))
        .await
        .expect("ok");
    let a = identity("a");
    store
        .set_address("AABBCCDDEEFF", "192.0.2.5")
        .await
        .expect("ok");
    store
        .mark_needs_pairing("AABBCCDDEEFF", Some(&a))
        .await
        .expect("ok");
    store
        .clear_needs_pairing("AABBCCDDEEFF", &a)
        .await
        .expect("ok");
    store
        .complete_device_info(
            "AABBCCDDEEFF",
            DeviceInfo {
                manufacturer: "Google".to_owned(),
                ..DeviceInfo::default()
            },
        )
        .await
        .expect("ok");
    let tv = store.get("AABBCCDDEEFF").expect("a TV");
    assert_eq!(tv.name(), "Living room");
    assert_eq!(tv.address(), "192.0.2.5");
    assert_eq!(tv.manufacturer(), "Google");
    // And so does the file.
    let stored: Vec<Tv> = serde_json::from_str(&read(&dir, FILE_NAME)).expect("stored TVs");
    assert_eq!(stored, [tv]);
}

#[tokio::test]
async fn each_update_comes_back_through_the_changes_with_its_flags() {
    let dir = TestDir::new();
    let store = store_with_a_tv(&dir).await;
    let mut changes = store.changes();
    let Some(DeviceChange::Added(_)) = changes.next().await else {
        panic!("the stored TV first");
    };
    let mut next = async || match changes.next().await {
        Some(DeviceChange::Updated { old, new }) => new.changed(&old),
        other => panic!("not an update: {other:?}"),
    };
    let a = identity("a");

    store
        .set_address("AABBCCDDEEFF", "192.0.2.7")
        .await
        .expect("ok");
    let flags = next().await;
    assert_eq!(
        flags,
        Changed {
            connection: true,
            ..Changed::default()
        }
    );
    store
        .mark_needs_pairing("AABBCCDDEEFF", Some(&a))
        .await
        .expect("ok");
    let mark = Changed {
        mark: true,
        ..Changed::default()
    };
    assert_eq!(next().await, mark);
    store
        .clear_needs_pairing("AABBCCDDEEFF", &a)
        .await
        .expect("ok");
    assert_eq!(next().await, mark);
    let info = DeviceInfo {
        manufacturer: "Google".to_owned(),
        model: "Chromecast HD".to_owned(),
    };
    store
        .complete_device_info("AABBCCDDEEFF", info)
        .await
        .expect("ok");
    assert_eq!(
        next().await,
        Changed {
            device_info: true,
            ..Changed::default()
        }
    );
    // Voice support added by a connection: the TV is asked for voice, and gets its entity
    // (design D2, D5 of the change voice-by-support).
    store.set_supports_voice("AABBCCDDEEFF").await.expect("ok");
    assert_eq!(
        next().await,
        Changed {
            connection: true,
            entities: true,
            ..Changed::default()
        }
    );
    // A version changes neither the connection nor the entities.
    store
        .set_versions("AABBCCDDEEFF", "7.1.1035172387", "12")
        .await
        .expect("ok");
    assert_eq!(next().await, Changed::default());
}

/// A connection only adds voice support: a TV stored as supporting it writes nothing, and no
/// call removes it (design D1 of the change voice-by-support).
#[tokio::test]
async fn voice_support_is_only_added_by_a_connection() {
    let dir = TestDir::new();
    let store = store_with_a_tv(&dir).await;
    assert!(!store.get("AABBCCDDEEFF").expect("a TV").supports_voice());
    assert!(store.set_supports_voice("AABBCCDDEEFF").await.expect("ok"));
    assert!(store.get("AABBCCDDEEFF").expect("a TV").supports_voice());
    let stored: Vec<Tv> = serde_json::from_str(&read(&dir, FILE_NAME)).expect("stored TVs");
    assert!(stored[0].supports_voice());
    let written = read(&dir, FILE_NAME);
    let before = modified(&dir);
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(!store.set_supports_voice("AABBCCDDEEFF").await.expect("ok"));
    assert_eq!(read(&dir, FILE_NAME), written, "nothing is written");
    assert_eq!(modified(&dir), before);
    assert!(store.get("AABBCCDDEEFF").expect("a TV").supports_voice());
    assert!(!store.set_supports_voice("other").await.expect("ok"));
}

/// A version the TV reports is stored when it differs; an empty one leaves the stored one
/// (design D9 of the change voice-by-support).
#[tokio::test]
async fn the_versions_are_stored_when_they_differ() {
    let dir = TestDir::new();
    let store = store_with_a_tv(&dir).await;
    let versions = |store: &TvStore| {
        let tv = store.get("AABBCCDDEEFF").expect("a TV");
        (
            tv.remote_service_version().to_owned(),
            tv.os_version().to_owned(),
        )
    };
    assert_eq!(versions(&store), (String::new(), String::new()));
    // Nothing reported: nothing written.
    assert!(
        !store
            .set_versions("AABBCCDDEEFF", "", "")
            .await
            .expect("ok")
    );
    // A new version.
    assert!(
        store
            .set_versions("AABBCCDDEEFF", "7.1.1035172387", "")
            .await
            .expect("ok")
    );
    assert_eq!(
        versions(&store),
        ("7.1.1035172387".to_owned(), String::new())
    );
    // The same: nothing written.
    let written = read(&dir, FILE_NAME);
    assert!(
        !store
            .set_versions("AABBCCDDEEFF", "7.1.1035172387", "")
            .await
            .expect("ok")
    );
    assert_eq!(read(&dir, FILE_NAME), written, "nothing is written");
    // An update of the TV, and its Android version.
    assert!(
        store
            .set_versions("AABBCCDDEEFF", "7.2.1100000000", "12")
            .await
            .expect("ok")
    );
    assert_eq!(
        versions(&store),
        ("7.2.1100000000".to_owned(), "12".to_owned())
    );
    // An empty version leaves the stored one.
    assert!(
        !store
            .set_versions("AABBCCDDEEFF", "", "")
            .await
            .expect("ok")
    );
    assert_eq!(
        versions(&store),
        ("7.2.1100000000".to_owned(), "12".to_owned())
    );
}

/// Push-to-talk support is stored whatever the manufacturer; the same value writes nothing, a
/// change is an entity change and not a connection change (design D17 of the change
/// voice-assistant).
#[tokio::test]
async fn push_to_talk_support_is_stored_when_it_differs() {
    let dir = TestDir::new();
    let store = store_with_a_tv(&dir).await;
    let mut changes = store.changes();
    let Some(DeviceChange::Added(_)) = changes.next().await else {
        panic!("the stored TV first");
    };
    assert!(
        !store
            .get("AABBCCDDEEFF")
            .expect("a TV")
            .supports_push_to_talk()
    );
    let written = read(&dir, FILE_NAME);
    assert!(
        !store
            .set_push_to_talk("AABBCCDDEEFF", false)
            .await
            .expect("ok")
    );
    assert_eq!(read(&dir, FILE_NAME), written, "nothing is written");
    assert!(
        store
            .set_push_to_talk("AABBCCDDEEFF", true)
            .await
            .expect("ok")
    );
    let Some(DeviceChange::Updated { old, new }) = changes.next().await else {
        panic!("an update");
    };
    assert_eq!(
        new.changed(&old),
        Changed {
            entities: true,
            ..Changed::default()
        }
    );
    assert!(new.supports_push_to_talk());
    let stored: Vec<Tv> = serde_json::from_str(&read(&dir, FILE_NAME)).expect("stored TVs");
    assert!(stored[0].supports_push_to_talk());
    assert!(
        !store
            .set_push_to_talk("AABBCCDDEEFF", true)
            .await
            .expect("ok")
    );
    assert!(
        store
            .set_push_to_talk("AABBCCDDEEFF", false)
            .await
            .expect("ok")
    );
}

// The deletion of the Python files (design D14).

/// Waits until `done` holds, at most five seconds.
async fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..500 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("not within five seconds: {what}");
}

#[tokio::test]
async fn a_removed_tv_takes_its_identity_files_and_leaves_the_others() {
    let dir = TestDir::fixture("v0.5-profiles");
    let (store, _) = open(&dir).await;
    let config = read(&dir, python::CONFIG_JSON);
    assert!(
        store
            .devices()
            .remove("0A1B2C3D4E02")
            .await
            .expect("removed")
    );
    eventually("the files of the removed TV are deleted", || {
        !dir.files().iter().any(|name| name.contains("0A1B2C3D4E02"))
    })
    .await;
    assert_eq!(
        dir.files(),
        [
            "androidtv_0A1B2C3D4E03_remote_cert.pem",
            "androidtv_0A1B2C3D4E03_remote_key.pem",
            "config.json",
            "devices.json",
        ]
    );
    assert_eq!(read(&dir, python::CONFIG_JSON), config);
}

#[tokio::test]
async fn a_tv_paired_in_this_driver_takes_no_python_file() {
    let dir = TestDir::fixture("v0.5-profiles");
    let (store, _) = open(&dir).await;
    let mut tv = Tv::new("0A1B2C3D4EFF");
    tv.set_identity(Some(identity("new")));
    store.devices().add_or_update(tv).await.expect("added");
    let before = dir.files();
    assert!(
        store
            .devices()
            .remove("0A1B2C3D4EFF")
            .await
            .expect("removed")
    );
    // The changes are handled in order: once the next TV's files are gone, the first removal
    // was handled too.
    assert!(
        store
            .devices()
            .remove("0A1B2C3D4E02")
            .await
            .expect("removed")
    );
    eventually("the files of the second TV are deleted", || {
        !dir.files().iter().any(|name| name.contains("0A1B2C3D4E02"))
    })
    .await;
    let expected: Vec<String> = before
        .into_iter()
        .filter(|name| !name.contains("0A1B2C3D4E02"))
        .collect();
    assert_eq!(dir.files(), expected);
}

#[tokio::test]
async fn when_no_tv_is_left_the_python_files_go_and_no_other_file() {
    let dir = TestDir::fixture("leftover-shared");
    // Files of the Python driver's names that no TV recorded, and files of other names.
    dir.write("androidtv_0A1B2C3D4E99_remote_key.pem", "x");
    dir.write("other.pem", "x");
    dir.write("target.txt", "x");
    std::os::unix::fs::symlink(
        dir.path().join("target.txt"),
        dir.path().join("androidtv_LINK_remote_cert.pem"),
    )
    .expect("a link");
    let (store, _) = open(&dir).await;
    // The TV kept its own identity; the shared files belong to nobody.
    let tv = store.get("0A1B2C3D4E08").expect("imported");
    assert_eq!(tv.python_files().len(), 2);
    store.devices().clear().await.expect("cleared");
    eventually("only the files of other names are left", || {
        dir.files() == ["devices.json", "other.pem", "target.txt"]
    })
    .await;
    assert_eq!(read(&dir, FILE_NAME), "[]");
}

#[tokio::test]
async fn names_from_a_restored_backup_that_are_no_python_file_names_are_not_deleted() {
    let dir = TestDir::new();
    dir.write("other.pem", "x");
    dir.write("androidtv_A1_remote_cert.pem", "x");
    let (store, _) = open(&dir).await;
    let backup = r#"[{"id": "A1", "python_files": ["other.pem", "../other.pem", "androidtv_A1_remote_cert.pem"]}, {"id": "A2"}]"#;
    let tvs: Vec<Tv> = serde_json::from_str(backup).expect("a backup");
    store.devices().replace(tvs).await.expect("restored");
    assert!(store.devices().remove("A1").await.expect("removed"));
    eventually("the recorded Python file is deleted", || {
        !dir.path().join("androidtv_A1_remote_cert.pem").exists()
    })
    .await;
    assert_eq!(dir.files(), ["devices.json", "other.pem"]);
}

#[tokio::test]
async fn a_file_that_cannot_be_deleted_is_logged_and_the_store_works_on() {
    let dir = TestDir::new();
    // A directory cannot be removed as a file.
    fs::create_dir(dir.path().join("androidtv_A1_remote_cert.pem")).expect("a directory");
    let log = capture_async_log();
    let (store, _) = open(&dir).await;
    let tvs: Vec<Tv> = serde_json::from_str(
        r#"[{"id": "A1", "python_files": ["androidtv_A1_remote_cert.pem"]}, {"id": "A2", "python_files": ["androidtv_A2_remote_key.pem"]}]"#,
    )
    .expect("TVs");
    dir.write("androidtv_A2_remote_key.pem", "x");
    store.devices().replace(tvs).await.expect("stored");
    assert!(store.devices().remove("A1").await.expect("removed"));
    assert!(store.devices().remove("A2").await.expect("removed"));
    eventually("the second TV's file is deleted", || {
        !dir.path().join("androidtv_A2_remote_key.pem").exists()
    })
    .await;
    let text = log.text();
    assert!(
        text.lines().any(|line| line.starts_with("WARN")
            && line.contains("androidtv_A1_remote_cert.pem")
            && line.contains("cannot be deleted")),
        "{text}"
    );
    assert!(dir.path().join("androidtv_A1_remote_cert.pem").is_dir());
    // The store works on.
    store
        .devices()
        .add_or_update(Tv::new("A3"))
        .await
        .expect("stored");
    assert!(store.set_address("A3", "192.0.2.3").await.expect("ok"));
}
