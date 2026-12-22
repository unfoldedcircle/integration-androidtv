//! Capability `device-configuration`: the import of each historic form of the Python driver's
//! configuration directory, the starts after it, and a session with an imported identity.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

#![cfg(unix)]

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use androidtv_remote::session::{Options, Session};
use fake_tv::{SimulatedTv, TvConfig};
use intg_androidtv::store::{Attention, FILE_NAME, Opened, Tv, TvStore, check_backup};
use serde_json::{Value, json};
use support::{CapturedLog, TestDir, fixture_text};

/// What an import found and left.
struct Imported {
    dir: TestDir,
    store: TvStore,
    opened: Opened,
    log: String,
}

/// Imports the fixture `name` on a copy, and checks what every import must leave: the files of
/// the Python driver byte for byte unchanged, `devices.json` the only new file, readable by the
/// driver's user only, and every stored identity loads.
async fn import(name: &str) -> Imported {
    let dir = TestDir::fixture(name);
    let before = dir.snapshot();
    let log = CapturedLog::start();
    let (store, opened) = TvStore::open(dir.path()).await.expect("opened");
    let log = log.text();

    let mut after = dir.snapshot();
    let own = after.remove(FILE_NAME).expect("devices.json is stored");
    assert_eq!(after, before, "a file of the Python driver changed");
    let mode = fs::metadata(dir.file(FILE_NAME))
        .expect("stored")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    let stored: Vec<Tv> = serde_json::from_slice(&own).expect("stored TVs");
    assert_eq!(stored, store.all());
    for tv in store.all() {
        if let Some(identity) = tv.identity() {
            identity.load().expect("the imported identity loads");
        }
    }
    assert!(!log.contains("BEGIN"), "{log}");
    Imported {
        dir,
        store,
        opened,
        log,
    }
}

/// The stored form of the TVs.
fn stored(store: &TvStore) -> Vec<Value> {
    store
        .all()
        .iter()
        .map(|tv| serde_json::to_value(tv).expect("JSON"))
        .collect()
}

/// The stored identity of the TV `id`'s own files in the fixture `name`, with their names.
fn own_identity(name: &str, id: &str) -> (Value, Value) {
    let certificate = format!("androidtv_{id}_remote_cert.pem");
    let key = format!("androidtv_{id}_remote_key.pem");
    let identity = json!({
        "certificate": fixture_text(name, &certificate),
        "key": fixture_text(name, &key),
    });
    (identity, json!([certificate, key]))
}

/// The shared identity of the single-device versions in the fixture `name`.
fn shared_identity(name: &str) -> (Value, Value) {
    let identity = json!({
        "certificate": fixture_text(name, "androidtv_remote_cert.pem"),
        "key": fixture_text(name, "androidtv_remote_key.pem"),
    });
    (
        identity,
        json!(["androidtv_remote_cert.pem", "androidtv_remote_key.pem"]),
    )
}

/// The stored form of a TV: `members` over the defaults, with an identity and its files.
fn tv(members: Value, identity: Option<(Value, Value)>) -> Value {
    let mut tv = json!({
        "name": members["id"],
        "address": "",
        "manufacturer": "",
        "model": "",
        "needs_pairing": false,
        "cast_media_info": false,
        "cast_volume": false,
        "volume_step": 10,
        "internet_metadata": false,
        // `use_voice` false or missing: not supporting voice until a connection reports it
        // (design D3 of the change voice-by-support).
        "supports_voice": false,
        // No versions until the TV reports them.
        "remote_service_version": "",
        "os_version": "",
        // Not known until the first connection (design D17 of the change voice-assistant).
        "supports_push_to_talk": false,
        // An imported TV has the default long-press duration (design D15 of the change
        // remote-entity).
        "long_press_ms": 800,
        // And the default connection wait (design D3 of the change connect-wait).
        "connect_wait_ms": 1500,
        // And the default reconnection settings (design D4 of the change reconnect-policy).
        "reconnect_initial_ms": 500,
        "reconnect_max_ms": 5000,
        "reconnect_factor": 2.0,
    });
    let object = tv.as_object_mut().expect("an object");
    for (name, value) in members.as_object().expect("an object") {
        object.insert(name.clone(), value.clone());
    }
    if let Some((identity, files)) = identity {
        object.insert("identity".to_owned(), identity);
        object.insert("python_files".to_owned(), files);
    }
    tv
}

// One test per historic form (design D13).

/// Spec: "Upgrade from a single-device version".
#[tokio::test]
async fn v0_4_single_device() {
    let imported = import("v0.4-single").await;
    assert!(matches!(imported.opened, Opened::Imported { tvs: 1, .. }));
    assert_eq!(
        stored(&imported.store),
        [tv(
            json!({"id": "0A1B2C3D4E01", "name": "Living room TV", "address": "192.0.2.11"}),
            Some(shared_identity("v0.4-single"))
        )]
    );
}

/// Spec: "Upgrade": two paired TVs, one of them marked by the Python driver.
#[tokio::test]
async fn v0_5_device_profiles() {
    let imported = import("v0.5-profiles").await;
    assert_eq!(
        imported.opened,
        Opened::Imported {
            tvs: 2,
            without_identity: Vec::new()
        }
    );
    assert_eq!(
        stored(&imported.store),
        [
            tv(
                json!({"id": "0A1B2C3D4E02", "name": "Living room TV", "address": "192.0.2.21",
                    "manufacturer": "NVIDIA", "model": "SHIELD Android TV"}),
                Some(own_identity("v0.5-profiles", "0A1B2C3D4E02"))
            ),
            tv(
                json!({"id": "0A1B2C3D4E03", "name": "Bedroom TV", "address": "192.0.2.22",
                    "manufacturer": "onn", "model": "4K Streaming Box", "needs_pairing": true}),
                Some(own_identity("v0.5-profiles", "0A1B2C3D4E03"))
            ),
        ]
    );
}

#[tokio::test]
async fn v0_7_cast() {
    let imported = import("v0.7-cast").await;
    assert_eq!(
        stored(&imported.store),
        [tv(
            json!({"id": "0A1B2C3D4E04", "name": "Kitchen TV", "address": "192.0.2.31",
                "manufacturer": "Google", "model": "Chromecast HD", "cast_media_info": true,
                "internet_metadata": true}),
            Some(own_identity("v0.7-cast", "0A1B2C3D4E04"))
        )]
    );
}

/// Spec: "A volume step written as a decimal number".
#[tokio::test]
async fn v0_7_3_volume() {
    let imported = import("v0.7.3-volume").await;
    assert_eq!(
        stored(&imported.store),
        [
            tv(
                json!({"id": "0A1B2C3D4E05", "name": "Living room TV", "address": "192.0.2.41",
                    "manufacturer": "Google", "model": "Chromecast HD", "cast_media_info": true,
                    "cast_volume": true, "volume_step": 5}),
                Some(own_identity("v0.7.3-volume", "0A1B2C3D4E05"))
            ),
            tv(
                json!({"id": "0A1B2C3D4E06", "name": "Office TV", "address": "192.0.2.42",
                    "manufacturer": "NVIDIA", "model": "SHIELD Android TV", "volume_step": 20}),
                Some(own_identity("v0.7.3-volume", "0A1B2C3D4E06"))
            ),
        ]
    );
    assert!(!imported.log.contains("volume_step"), "{}", imported.log);
}

/// Spec: "Import of one TV", and a second TV.
#[tokio::test]
async fn v0_10_voice() {
    let imported = import("v0.10-voice").await;
    assert_eq!(
        stored(&imported.store),
        [
            tv(
                json!({"id": "AABBCCDDEEFF", "name": "TV", "address": "192.0.2.20",
                    "manufacturer": "Google", "model": "Chromecast HD", "cast_media_info": true,
                    "volume_step": 5, "supports_voice": true}),
                Some(own_identity("v0.10-voice", "AABBCCDDEEFF"))
            ),
            tv(
                json!({"id": "0A1B2C3D4E07", "name": "Bedroom TV", "address": "192.0.2.51",
                    "manufacturer": "NVIDIA", "model": "SHIELD Android TV",
                    "internet_metadata": true}),
                Some(own_identity("v0.10-voice", "0A1B2C3D4E07"))
            ),
        ]
    );
    // The entities are derived from the identifier, which is taken over unchanged.
    let tv = imported.store.get("AABBCCDDEEFF").expect("imported");
    assert!(!tv.needs_pairing());
}

/// An identity the Python driver stored, imported by the store, connects to a TV without a new
/// pairing: the key form PKCS#1 as the Python driver wrote it (design D13).
#[tokio::test]
async fn an_imported_identity_connects_to_the_tv() {
    assert!(
        fixture_text("v0.10-voice", "androidtv_0A1B2C3D4E07_remote_key.pem")
            .starts_with("-----BEGIN RSA PRIVATE KEY-----"),
        "the fixture's key is PKCS#1"
    );
    let imported = import("v0.10-voice").await;
    let stored = imported.store.get("0A1B2C3D4E07").expect("imported");
    let identity = stored
        .identity()
        .expect("the TV's own identity")
        .load()
        .expect("loads");

    // The simulated TV accepts every client certificate, as a TV that paired with it does, and
    // checks the handshake's signature against it: the imported key belongs to the imported
    // certificate. The fixture's address is a documentation address, so the session goes to
    // the simulated TV's.
    let tv = SimulatedTv::start(TvConfig {
        mac: "0A:1B:2C:3D:4E:07".to_owned(),
        manufacturer: "NVIDIA".to_owned(),
        model: "SHIELD Android TV".to_owned(),
        ..TvConfig::default()
    })
    .await;
    let session = Session::connect(
        tv.address(),
        tv.remote_port(),
        &identity,
        Options {
            timeout: Duration::from_secs(5),
            ..Options::default()
        },
    )
    .await
    .expect("the session is ready");
    assert_eq!(session.info().device.manufacturer, "NVIDIA");
    assert_eq!(session.info().device.model, "SHIELD Android TV");
    // The TV counts the session once it has started it.
    let record = tokio::time::timeout(Duration::from_secs(5), tv.wait_for(|r| r.sessions == 1))
        .await
        .expect("the TV started the session");
    assert_eq!((record.open, record.rejected), (1, 0));
    assert_eq!(record.pairing_connections, 0, "no new pairing");
}

/// Spec: "The TV has its own identity".
#[tokio::test]
async fn leftover_shared_files() {
    let imported = import("leftover-shared").await;
    assert_eq!(
        stored(&imported.store),
        [tv(
            json!({"id": "0A1B2C3D4E08", "name": "Living room TV", "address": "192.0.2.61",
                "manufacturer": "Google", "model": "Chromecast HD"}),
            Some(own_identity("leftover-shared", "0A1B2C3D4E08"))
        )]
    );
}

/// Spec: "Two TVs and the files of a single-device version".
#[tokio::test]
async fn two_tvs_without_identity_and_the_shared_files() {
    let imported = import("two-without-identity").await;
    assert_eq!(
        imported.opened,
        Opened::Imported {
            tvs: 2,
            without_identity: vec!["0A1B2C3D4E0A".to_owned()]
        }
    );
    assert_eq!(
        stored(&imported.store),
        [
            tv(
                json!({"id": "0A1B2C3D4E09", "name": "Living room TV", "address": "192.0.2.71"}),
                Some(shared_identity("two-without-identity"))
            ),
            tv(
                json!({"id": "0A1B2C3D4E0A", "name": "Bedroom TV", "address": "192.0.2.72",
                    "needs_pairing": true}),
                None
            ),
        ]
    );
}

/// Spec: "The identity files are missing" and "An identity file cannot be read".
#[tokio::test]
async fn missing_and_broken_identities() {
    let imported = import("missing-and-broken").await;
    let mut broken = tv(
        json!({"id": "0A1B2C3D4E0C", "name": "Bedroom TV", "address": "192.0.2.82",
            "manufacturer": "onn", "model": "4K Streaming Box", "needs_pairing": true}),
        None,
    );
    // The files stay the TV's, to be deleted with it.
    broken["python_files"] = json!([
        "androidtv_0A1B2C3D4E0C_remote_cert.pem",
        "androidtv_0A1B2C3D4E0C_remote_key.pem"
    ]);
    assert_eq!(
        stored(&imported.store),
        [
            tv(
                json!({"id": "0A1B2C3D4E0B", "name": "Living room TV", "address": "192.0.2.81",
                    "manufacturer": "Google", "model": "Chromecast HD", "needs_pairing": true}),
                None
            ),
            broken,
        ]
    );
    // The log names the TVs, not the content of the files.
    let log = &imported.log;
    assert!(
        log.contains("0A1B2C3D4E0B") && log.contains("0A1B2C3D4E0C"),
        "{log}"
    );
    let certificate = fixture_text(
        "missing-and-broken",
        "androidtv_0A1B2C3D4E0C_remote_cert.pem",
    );
    let body = certificate.lines().nth(1).expect("a line of base64");
    assert!(!log.contains(body), "{log}");

    // Pairing it again keeps the TV and its identifier.
    let mut paired = imported.store.get("0A1B2C3D4E0C").expect("imported");
    let generated = androidtv_remote::Identity::generate("test").expect("an identity");
    let identity =
        intg_androidtv::store::StoredIdentity::new(generated.certificate_pem, generated.key_pem);
    paired.set_identity(Some(identity));
    paired.set_needs_pairing(false);
    let stored_tv = imported.store.get("0A1B2C3D4E0C").expect("imported");
    let merged = Tv::merge(Some(&stored_tv), &stored_tv, paired);
    imported
        .store
        .devices()
        .add_or_update(merged)
        .await
        .expect("stored");
    let tv = imported.store.get("0A1B2C3D4E0C").expect("paired");
    assert!(!tv.needs_pairing());
    assert!(tv.identity().expect("an identity").load().is_ok());
}

/// Spec: "An entry without an identifier", "A volume step of the wrong kind", "Unknown members".
#[tokio::test]
async fn odd_entries() {
    let imported = import("odd-entries").await;
    assert_eq!(
        stored(&imported.store),
        [tv(
            json!({"id": "0A1B2C3D4E0D", "name": "Living room TV", "address": "192.0.2.92",
                "manufacturer": "Google", "model": "Chromecast HD", "cast_media_info": true,
                "cast_volume": true}),
            Some(own_identity("odd-entries", "0A1B2C3D4E0D"))
        )]
    );
    let log = &imported.log;
    let left_out: Vec<&str> = log
        .lines()
        .filter(|line| line.contains("is left out"))
        .collect();
    assert_eq!(left_out.len(), 2, "{log}");
    assert!(left_out[0].contains("position=0") && left_out[1].contains("position=1"));
    assert!(
        log.lines()
            .any(|line| line.contains("volume_step") && line.contains("0A1B2C3D4E0D")),
        "{log}"
    );
    // Neither the values nor the unknown member.
    assert!(
        !log.contains("No identifier") && !log.contains("backoff_max"),
        "{log}"
    );
}

/// Spec: "Damaged Python file".
#[tokio::test]
async fn a_damaged_python_file_is_not_imported_and_not_changed() {
    let dir = TestDir::fixture("damaged");
    let before = dir.snapshot();
    let log = CapturedLog::start();
    let (store, opened) = TvStore::open(dir.path()).await.expect("opened");
    let log = log.text();
    assert_eq!(opened, Opened::Empty);
    assert!(store.all().is_empty());
    assert_eq!(dir.snapshot(), before);
    assert!(
        log.lines()
            .any(|line| line.contains("config.json") && line.contains("line 1")),
        "{log}"
    );
    assert!(!log.contains("Living room"), "{log}");
}

// The starts after an import.

/// Spec: "Second start".
#[tokio::test]
async fn a_removed_tv_stays_removed() {
    let imported = import("v0.10-voice").await;
    let removed = imported.store.devices().remove("0A1B2C3D4E07").await;
    assert!(removed.expect("removed"));
    let (store, opened) = TvStore::open(imported.dir.path()).await.expect("opened");
    assert_eq!(opened, Opened::Own { tvs: 1 });
    let ids: Vec<String> = store.all().iter().map(|tv| tv.id().to_owned()).collect();
    assert_eq!(ids, ["AABBCCDDEEFF"]);
}

/// Spec: "All TVs removed".
#[tokio::test]
async fn all_tvs_removed_do_not_come_back() {
    let imported = import("v0.10-voice").await;
    imported.store.devices().clear().await.expect("cleared");
    assert_eq!(imported.dir.read(FILE_NAME), "[]");
    let (store, opened) = TvStore::open(imported.dir.path()).await.expect("opened");
    assert_eq!(opened, Opened::Own { tvs: 0 });
    assert!(store.all().is_empty());
}

/// Spec: "Damaged own configuration" and "Damaged file".
#[tokio::test]
async fn a_damaged_own_file_is_kept_apart_and_nothing_imported_again() {
    let imported = import("v0.10-voice").await;
    let own = imported.dir.read(FILE_NAME);
    let cut = &own[..own.len() / 2];
    imported.dir.write(FILE_NAME, cut);

    let log = CapturedLog::start();
    let (store, opened) = TvStore::open(imported.dir.path()).await.expect("opened");
    let log = log.text();
    let Opened::SetAside { file } = opened else {
        panic!("not set aside: {opened:?}");
    };
    assert_eq!(fs::read_to_string(&file).expect("kept"), cut);
    assert!(store.all().is_empty());
    assert_eq!(imported.dir.read(FILE_NAME), "[]");
    // The log names the problem and where the content is kept, not the content.
    assert!(
        log.contains("devices.json") && log.contains("line"),
        "{log}"
    );
    assert!(log.contains(&*file.to_string_lossy()), "{log}");
    assert!(!log.contains("BEGIN") && !log.contains("Bedroom"), "{log}");

    // The user can restore a backup.
    let backup: Vec<Tv> = serde_json::from_str(&own).expect("the backup");
    store.devices().replace(backup).await.expect("restored");
    assert_eq!(store.all().len(), 2);
}

/// Spec: "First start".
#[tokio::test]
async fn a_first_start_waits_for_a_setup() {
    let dir = TestDir::new();
    let (store, opened) = TvStore::open(dir.path()).await.expect("opened");
    assert_eq!(opened, Opened::Empty);
    assert!(store.all().is_empty());
    assert_eq!(dir.snapshot(), BTreeMap::new());
}

// The driver's own file across versions (task 1.5 of the change shield-apps).

/// `tests/fixtures/own/devices.json`: a TV as the driver stored it before the SHIELD's apps
/// (every member of that version, no `shield`, no `store_fallback`), and a SHIELD paired for its
/// apps with the mark and the option for the Play Store off. Invented like the Python fixtures:
/// addresses of `192.0.2.0/24`, each identity a fresh 2048-bit RSA key with a self-signed
/// certificate of the subject `CN=fixture` (`openssl req -x509 -newkey rsa:2048 -nodes -days
/// 3650 -subj "/CN=fixture"`), the key as OpenSSL 3 writes it (PKCS#8).
fn own_fixture() -> String {
    own_file("devices.json")
}

/// The file `name` of `tests/fixtures/own`.
fn own_file(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/own");
    fs::read_to_string(path.join(name)).expect("the fixture")
}

/// Spec `device-configuration` "Upgrade" and "Restore": both records are read with every value,
/// and written back unchanged by a change that does not touch them, but for the connection wait
/// and the reconnection settings they did not have, which are added as their defaults (spec
/// "Configuration of an earlier version"), and for the voice option, which is written as voice
/// support with empty versions (spec "Voice support of a TV stored before comes from its voice
/// option").
#[tokio::test]
async fn an_older_record_and_a_shield_record_round_trip_unchanged() {
    let fixture = own_fixture();
    let mut expected: Value = serde_json::from_str(&fixture).expect("JSON");
    for tv in expected.as_array_mut().expect("a list") {
        assert!(tv.get("connect_wait_ms").is_none(), "an older record");
        assert!(tv.get("reconnect_initial_ms").is_none(), "an older record");
        tv["connect_wait_ms"] = json!(1500);
        tv["reconnect_initial_ms"] = json!(500);
        tv["reconnect_max_ms"] = json!(5000);
        tv["reconnect_factor"] = json!(2.0);
        let object = tv.as_object_mut().expect("an object");
        let voice = object
            .remove("voice")
            .expect("an older record has the option");
        object.insert("supports_voice".to_owned(), voice);
        object.insert("remote_service_version".to_owned(), json!(""));
        object.insert("os_version".to_owned(), json!(""));
    }
    let dir = TestDir::new();
    dir.write(FILE_NAME, &fixture);
    let (store, opened) = TvStore::open(dir.path()).await.expect("opened");
    assert_eq!(opened, Opened::Own { tvs: 2 });

    let older = store.get("0A1B2C3D4E01").expect("the older TV");
    assert_eq!(older.shield(), None);
    // A TV of an earlier version has no ADB (spec "Upgrade" of the change adb-features).
    assert!(store.all().iter().all(|tv| tv.adb().is_none()));
    // The option on: supporting voice; off: not.
    assert!(older.supports_voice());
    assert_eq!(
        (older.remote_service_version(), older.os_version()),
        ("", "")
    );
    assert!(older.options().store_fallback);
    older
        .identity()
        .expect("an identity")
        .load()
        .expect("loads");
    let shield = store.get("0A1B2C3D4E02").expect("the SHIELD");
    let pairing = shield.shield().expect("the SHIELD pairing");
    assert!(pairing.needs_pairing());
    assert_eq!(pairing.client_id(), "0f1e2d3c4b5a6978");
    pairing.load().expect("the SHIELD identity loads");
    assert!(!shield.options().store_fallback);
    assert!(!shield.supports_voice());
    assert_eq!(stored(&store), expected.as_array().expect("a list").clone());

    // A change of another member writes both records back as they were.
    store
        .set_address("0A1B2C3D4E01", "192.0.2.99")
        .await
        .expect("stored");
    store
        .set_address("0A1B2C3D4E01", "192.0.2.21")
        .await
        .expect("stored");
    let written: Value = serde_json::from_str(&dir.read(FILE_NAME)).expect("JSON");
    assert_eq!(written, expected);
    // And a restart reads them the same.
    let (again, _) = TvStore::open(dir.path()).await.expect("opened");
    assert_eq!(again.all(), store.all());
}

/// `tests/fixtures/own/devices-adb.json`: two TVs as the driver stores them with ADB (task 2.4 of
/// the change adb-features), one at the usual port, and a SHIELD paired for its apps at another
/// port that no longer knows the key. Every member of this version is there, so both are written
/// back as they are. Invented as `devices.json`, each ADB key a fresh one of its own (`openssl
/// genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048`).
#[tokio::test]
async fn records_with_adb_round_trip_unchanged() {
    let fixture = own_file("devices-adb.json");
    let expected: Value = serde_json::from_str(&fixture).expect("JSON");
    let dir = TestDir::new();
    dir.write(FILE_NAME, &fixture);
    let log = CapturedLog::start();
    let (store, opened) = TvStore::open(dir.path()).await.expect("opened");
    let log = log.text();
    assert_eq!(opened, Opened::Own { tvs: 2 });
    assert!(!log.contains("WARN") && !log.contains("BEGIN"), "{log}");

    let tv = store.get("0A1B2C3D4E03").expect("the TV");
    let adb = tv.adb().expect("ADB");
    assert_eq!((adb.port(), adb.needs_authorisation()), (5555, false));
    adb.load().expect("the ADB key loads");
    assert_eq!(tv.attention(), None);
    let shield = store.get("0A1B2C3D4E04").expect("the SHIELD");
    let marked = shield.adb().expect("ADB");
    assert_eq!((marked.port(), marked.needs_authorisation()), (5557, true));
    marked.load().expect("the ADB key loads");
    assert!(!marked.same_key(adb), "each TV has its own key");
    assert_eq!(shield.attention(), Some(Attention::AdbNotAuthorised));
    assert!(shield.shield().is_some());
    // As a backup, it can be restored.
    check_backup(&store.all()).expect("every key loads");
    assert_eq!(stored(&store), expected.as_array().expect("a list").clone());

    // A change of another member writes both records back as they were.
    for address in ["192.0.2.99", "192.0.2.23"] {
        store
            .set_address("0A1B2C3D4E03", address)
            .await
            .expect("stored");
    }
    let written: Value = serde_json::from_str(&dir.read(FILE_NAME)).expect("JSON");
    assert_eq!(written, expected);
    // And a restart reads them the same.
    let (again, _) = TvStore::open(dir.path()).await.expect("opened");
    assert_eq!(again.all(), store.all());
}
