//! Capability `device-configuration`: the backup and the restore of the SDK's standard setup
//! carry the stored TVs with their pairings, also between versions of the driver. The store's
//! check of a backup and its reason why a TV needs the user fit the SDK's hooks (change
//! sdk-update, design D3 and D4); the texts here are the test's, M4 brings its own.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

#![cfg(unix)]

mod support;

use intg_androidtv::metadata;
use intg_androidtv::store::{Adb, Attention, FILE_NAME, StoredIdentity, Tv, TvStore, check_backup};
use serde_json::{Value, json};
use support::adb::{key, secrets};
use support::{TestDir, fixture_text};
use ucr_integration::setup::{
    Candidate, DeviceSetup, DeviceSetupFlow, Search, SetupError, SetupUi,
};
use ucr_integration::{Integration, Text};
use ucr_integration_testing::{SetupResult, SetupSession, SetupStep, TestRemote};

/// A setup that finds and pairs nothing: these tests only back up and restore, with the store's
/// check of a backup and its reason why a TV needs the user.
struct OnlyStores;

impl DeviceSetup for OnlyStores {
    type Device = Tv;
    type Found = ();

    async fn discover(&self, _: &Search) -> Result<Vec<Candidate<()>>, SetupError> {
        Ok(Vec::new())
    }

    async fn pair(&self, _: &mut SetupUi, (): ()) -> Result<Tv, SetupError> {
        Err(SetupError::not_supported())
    }

    fn merge(&self, before: Option<&Tv>, stored: &Tv, edited: Tv) -> Tv {
        Tv::merge(before, stored, edited)
    }

    async fn check_restore(&self, tvs: &[Tv]) -> Result<(), SetupError> {
        check_backup(tvs).map_err(|refused| {
            SetupError::invalid_input(format!(
                "{} ({}): the pairing cannot be read.",
                refused.name(),
                refused.id()
            ))
        })
    }

    fn attention(&self, tv: &Tv) -> Option<Text> {
        tv.attention().map(|reason| match reason {
            Attention::NotPaired => Text::en("Not paired"),
            Attention::PairingRejected => Text::en("Pair again"),
            _ => Text::en("Needs attention"),
        })
    }
}

/// The driver with the store of `dir` and the standard setup, and a Remote connected to it.
async fn driver(dir: &TestDir) -> (TvStore, TestRemote) {
    let (store, _) = TvStore::open(dir.path()).await.expect("opened");
    let flow = DeviceSetupFlow::new(OnlyStores, store.devices().clone());
    let integration = Integration::builder(metadata().expect("metadata"))
        .listen(([127, 0, 0, 1], 0))
        .mdns(false)
        .setup(flow)
        .bind()
        .await
        .expect("bound");
    let address = integration.local_addr();
    tokio::spawn(integration.run_until(std::future::pending::<()>()));
    let remote = TestRemote::connect(address).await.expect("connected");
    (store, remote)
}

/// The PKCS#1 identity of a fixture, as the Python driver wrote it.
fn python_identity() -> StoredIdentity {
    StoredIdentity::new(
        fixture_text("v0.4-single", "androidtv_remote_cert.pem"),
        fixture_text("v0.4-single", "androidtv_remote_key.pem"),
    )
}

/// A PKCS#8 identity, as a pairing of this driver stores it.
fn new_identity() -> StoredIdentity {
    let generated = androidtv_remote::Identity::generate("test").expect("an identity");
    StoredIdentity::new(generated.certificate_pem, generated.key_pem)
}

/// Two TVs with identities and options.
fn two_tvs() -> Vec<Tv> {
    let mut first = Tv::new("AABBCCDDEEFF");
    first.set_name("Living room");
    first.set_address("192.0.2.20");
    first.set_manufacturer("Google");
    first.set_model("Chromecast HD");
    first.set_identity(Some(python_identity()));
    let options = first.options_mut();
    options.cast_media_info = true;
    options.cast_volume = true;
    options.set_volume_step(5);
    first.set_supports_voice(true);

    let mut second = Tv::new("0A1B2C3D4E07");
    second.set_name("Bedroom");
    second.set_address("192.0.2.51");
    second.set_identity(Some(new_identity()));
    second.options_mut().internet_metadata = true;
    vec![first, second]
}

/// Opens the backup or the restore page from the menu of the advanced setup: the setup and
/// the text of the page.
async fn open<'a>(
    remote: &'a mut TestRemote,
    action: &str,
    title: &str,
) -> (SetupSession<'a>, String) {
    let mut setup = remote
        .start_setup(true, json!({ "uc.expert": "true" }))
        .await
        .expect("a setup");
    setup
        .expect_page("Configuration mode")
        .await
        .expect("the menu");
    setup
        .answer(json!({ "uc.action": action }))
        .await
        .expect("answered");
    let page = setup.expect_page(title).await.expect("the page");
    let field = page.field("uc.config").expect("the text field");
    let text = field["field"]["textarea"]["value"]
        .as_str()
        .unwrap_or_default();
    (setup, text.to_owned())
}

/// The text of the backup page; the setup ends without a change.
async fn take_backup(remote: &mut TestRemote) -> String {
    let (mut setup, text) = open(remote, "backup", "Backup").await;
    setup
        .answer(json!({ "uc.config": "" }))
        .await
        .expect("answered");
    assert_eq!(
        setup.expect_result().await.expect("a result"),
        SetupResult::Completed
    );
    text
}

/// Restores `backup` on the restore page. The error message if the page was shown again.
async fn restore(remote: &mut TestRemote, backup: &str) -> Result<(), String> {
    let (mut setup, text) = open(remote, "restore", "Restore a backup").await;
    assert_eq!(text, "");
    setup
        .answer(json!({ "uc.config": backup }))
        .await
        .expect("answered");
    match setup.next().await.expect("the next step") {
        SetupStep::Done(SetupResult::Completed) => Ok(()),
        SetupStep::Page(page) => {
            let message = page.error_message().unwrap_or_default().to_owned();
            setup.abort().await.expect("aborted");
            Err(message)
        }
        other => panic!("unexpected: {other:?}"),
    }
}

/// Spec "Backup and restore": both TVs come back with their options and their pairings.
#[tokio::test]
async fn a_backup_of_two_paired_tvs_is_restored() {
    let dir = TestDir::new();
    let (store, mut remote) = driver(&dir).await;
    let tvs = two_tvs();
    store.devices().replace(tvs.clone()).await.expect("stored");

    let backup = take_backup(&mut remote).await;
    let parsed: Value = serde_json::from_str(&backup).expect("JSON");
    assert_eq!(parsed.as_array().map(Vec::len), Some(2));

    store.devices().clear().await.expect("cleared");
    assert!(store.all().is_empty());
    restore(&mut remote, &backup).await.expect("restored");
    assert_eq!(store.all(), tvs);
    for tv in store.all() {
        assert!(!tv.needs_pairing());
        tv.identity()
            .expect("an identity")
            .load()
            .expect("it loads");
    }
}

/// Spec `device-configuration` "Restore" and "What is stored for ADB" (the change adb-features): the
/// key, the port, the mark and the count of the setups come back, so that the TV needs no new dialog.
#[tokio::test]
async fn adb_is_kept_through_a_backup_and_a_restore() {
    let dir = TestDir::new();
    let (store, mut remote) = driver(&dir).await;
    let mut tvs = two_tvs();
    let first = Adb::new(key().pem.clone(), 5555);
    let mut again = first.set_up_again(42481);
    again.set_needs_authorisation(true);
    tvs[0].set_adb(Some(first));
    tvs[1].set_adb(Some(again));
    store.devices().replace(tvs.clone()).await.expect("stored");

    let backup = take_backup(&mut remote).await;
    store.devices().clear().await.expect("cleared");
    restore(&mut remote, &backup).await.expect("restored");
    assert_eq!(store.all(), tvs);
    for tv in store.all() {
        tv.adb().expect("ADB").load().expect("the key loads");
    }

    // A backup of a TV without ADB turns it off.
    let mut without: Value = serde_json::from_str(&backup).expect("JSON");
    for tv in without.as_array_mut().expect("a list") {
        tv.as_object_mut().expect("a TV").remove("adb");
    }
    let without = without.to_string();
    restore(&mut remote, &without).await.expect("restored");
    assert!(store.all().iter().all(|tv| tv.adb().is_none()));
}

/// Spec "What is stored for ADB": a backup whose key cannot be read is refused without quoting it.
#[tokio::test]
async fn a_backup_with_a_broken_adb_key_is_refused() {
    let dir = TestDir::new();
    let (store, mut remote) = driver(&dir).await;
    let mut tvs = two_tvs();
    tvs[1].set_adb(Some(Adb::new(key().pem.clone(), 5555)));
    store.devices().replace(tvs.clone()).await.expect("stored");
    let mut backup: Value = serde_json::from_str(&take_backup(&mut remote).await).expect("JSON");
    let cut: String = key()
        .pem
        .lines()
        .take(5)
        .map(|line| format!("{line}\n"))
        .collect();
    backup[1]["adb"]["key"] = json!(cut);
    let refused = restore(&mut remote, &backup.to_string()).await;
    let message = refused.expect_err("refused");
    assert_eq!(
        message,
        "Bedroom (0A1B2C3D4E07): the pairing cannot be read."
    );
    assert!(secrets(key()).iter().all(|part| !message.contains(part)));
    assert_eq!(store.all(), tvs, "nothing changed");
}

/// Spec "A backup of an earlier version".
#[tokio::test]
async fn a_backup_of_an_earlier_version_takes_the_defaults() {
    let dir = TestDir::new();
    let (store, mut remote) = driver(&dir).await;
    let identity = python_identity();
    let backup = json!([{
        "id": "AABBCCDDEEFF",
        "name": "Living room",
        "address": "192.0.2.20",
        "cast_media_info": true,
        "identity": {
            "certificate": fixture_text("v0.4-single", "androidtv_remote_cert.pem"),
            "key": fixture_text("v0.4-single", "androidtv_remote_key.pem"),
        },
    }]);
    restore(&mut remote, &backup.to_string())
        .await
        .expect("restored");
    let tv = store.get("AABBCCDDEEFF").expect("restored");
    assert!(tv.options().cast_media_info);
    assert!(!tv.options().cast_volume && !tv.options().internet_metadata);
    // Without the voice option, not supporting voice until a connection reports it (design D3
    // of the change voice-by-support).
    assert!(!tv.supports_voice());
    assert_eq!((tv.remote_service_version(), tv.os_version()), ("", ""));
    assert_eq!(tv.options().volume_step(), 10);
    assert!(!tv.needs_pairing());
    // Not known until the first connection (design D17 of the change voice-assistant).
    assert!(!tv.supports_push_to_talk());
    assert_eq!(tv.identity(), Some(&identity));
    tv.identity()
        .expect("an identity")
        .load()
        .expect("it loads");
}

/// Spec "A backup of a later version".
#[tokio::test]
async fn a_value_of_a_later_version_survives_a_change_of_the_address() {
    let dir = TestDir::new();
    let (store, mut remote) = driver(&dir).await;
    let backup = json!([{
        "id": "AABBCCDDEEFF",
        "name": "Living room",
        "address": "192.0.2.20",
        "later_option": { "mode": "fast", "level": 3 },
    }]);
    restore(&mut remote, &backup.to_string())
        .await
        .expect("restored");
    assert!(
        store
            .set_address("AABBCCDDEEFF", "192.0.2.21")
            .await
            .expect("stored")
    );

    let stored: Value = serde_json::from_str(&dir.read(FILE_NAME)).expect("JSON");
    assert_eq!(stored[0]["address"], "192.0.2.21");
    assert_eq!(
        stored[0]["later_option"],
        json!({ "mode": "fast", "level": 3 })
    );
    // And the backup of this version carries it on.
    let again = take_backup(&mut remote).await;
    let again: Value = serde_json::from_str(&again).expect("JSON");
    assert_eq!(
        again[0]["later_option"],
        json!({ "mode": "fast", "level": 3 })
    );
}

/// A text that is not a list of TVs is refused and changes nothing.
#[tokio::test]
async fn a_text_that_is_not_a_list_is_refused() {
    let dir = TestDir::new();
    let (store, mut remote) = driver(&dir).await;
    store.devices().replace(two_tvs()).await.expect("stored");
    let before = dir.read(FILE_NAME);
    for text in [
        r#"{"id": "AABBCCDDEEFF"}"#,
        r#"[{"name": "secret-value"}]"#,
        "not a backup",
    ] {
        let refused = restore(&mut remote, text).await.expect_err("refused");
        assert!(!refused.contains("secret-value"), "{refused}");
        assert_eq!(dir.read(FILE_NAME), before);
    }
    assert_eq!(store.all().len(), 2);
}

/// A backup with an identity that does not load is refused: the restore page again with a
/// message that names the TV and no value, and the stored TVs stay.
#[tokio::test]
async fn a_backup_with_a_broken_identity_is_refused() {
    let dir = TestDir::new();
    let (store, mut remote) = driver(&dir).await;
    let tvs = two_tvs();
    store.devices().replace(tvs.clone()).await.expect("stored");
    let before = dir.read(FILE_NAME);

    // The key of another identity: it does not belong to the certificate.
    let other_key = new_identity();
    let other_key: Value = serde_json::to_value(&other_key).expect("JSON");
    let backup = json!([
        { "id": "0A1B2C3D4E07", "name": "Bedroom" },
        {
            "id": "AABBCCDDEEFF",
            "name": "Living room",
            "identity": {
                "certificate": fixture_text("v0.4-single", "androidtv_remote_cert.pem"),
                "key": other_key["key"],
            },
        },
    ]);
    let refused = restore(&mut remote, &backup.to_string())
        .await
        .expect_err("refused");
    assert_eq!(
        refused,
        "Living room (AABBCCDDEEFF): the pairing cannot be read."
    );
    assert_eq!(dir.read(FILE_NAME), before);
    assert_eq!(store.all(), tvs);
}

/// A TV that needs the user is marked on the device page with the reason.
#[tokio::test]
async fn a_tv_that_needs_the_user_is_marked_on_the_device_page() {
    let dir = TestDir::new();
    let (store, mut remote) = driver(&dir).await;
    let mut tvs = two_tvs();
    tvs[1].set_identity(None);
    store.devices().replace(tvs).await.expect("stored");

    let mut setup = remote
        .start_setup(true, json!({ "uc.expert": "false" }))
        .await
        .expect("a setup");
    setup
        .expect_page("Configuration mode")
        .await
        .expect("the menu");
    setup
        .answer(json!({ "uc.action": "remove" }))
        .await
        .expect("answered");
    let SetupStep::Page(page) = setup.next().await.expect("the device page") else {
        panic!("not a page");
    };
    let items = &page.field("uc.device").expect("the devices")["field"]["dropdown"]["items"];
    let labels: Vec<_> = items
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["label"]["en"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(
        labels,
        [
            "Living room (AABBCCDDEEFF)",
            "! Bedroom (0A1B2C3D4E07): Not paired"
        ]
    );
    setup.abort().await.expect("aborted");
}

/// The long-press duration of a TV (design D15 of the change remote-entity): kept through a
/// backup and a restore; outside 500 to 3000, or missing, it is restored as 800.
#[tokio::test]
async fn the_long_press_duration_is_kept_through_a_backup_and_a_restore() {
    let dir = TestDir::new();
    let (store, mut remote) = driver(&dir).await;
    let mut tvs = two_tvs();
    tvs[0].options_mut().set_long_press_ms(1500);
    store.devices().replace(tvs.clone()).await.expect("stored");
    let stored: Value = serde_json::from_str(&dir.read(FILE_NAME)).expect("JSON");
    assert_eq!(stored[0]["long_press_ms"], 1500);

    let backup = take_backup(&mut remote).await;
    let parsed: Value = serde_json::from_str(&backup).expect("JSON");
    assert_eq!(parsed[0]["long_press_ms"], 1500);
    store.devices().clear().await.expect("cleared");
    restore(&mut remote, &backup).await.expect("restored");
    let restored = store.get("AABBCCDDEEFF").expect("restored");
    assert_eq!(restored.options().long_press_ms(), 1500);
    assert_eq!(
        store
            .get("0A1B2C3D4E07")
            .expect("restored")
            .options()
            .long_press_ms(),
        800
    );

    let mut edited = parsed;
    edited[0]["long_press_ms"] = json!(4000);
    edited[1]["long_press_ms"] = json!(100);
    restore(&mut remote, &edited.to_string())
        .await
        .expect("restored");
    for tv in store.all() {
        assert_eq!(tv.options().long_press_ms(), 800, "{}", tv.id());
    }
}

/// The connection wait of a TV (design D3 of the change connect-wait): kept through a backup and
/// a restore; outside 0 to 5000, or missing, it is restored as 1500, and the restore is not
/// refused. Spec `device-configuration` "Backup and restore", "A value out of range in a backup".
#[tokio::test]
async fn the_connection_wait_is_kept_through_a_backup_and_a_restore() {
    let dir = TestDir::new();
    let (store, mut remote) = driver(&dir).await;
    let mut tvs = two_tvs();
    tvs[0].options_mut().set_connect_wait_ms(3000);
    store.devices().replace(tvs.clone()).await.expect("stored");
    let stored: Value = serde_json::from_str(&dir.read(FILE_NAME)).expect("JSON");
    assert_eq!(stored[0]["connect_wait_ms"], 3000);

    let backup = take_backup(&mut remote).await;
    let parsed: Value = serde_json::from_str(&backup).expect("JSON");
    assert_eq!(parsed[0]["connect_wait_ms"], 3000);
    store.devices().clear().await.expect("cleared");
    restore(&mut remote, &backup).await.expect("restored");
    let restored = store.get("AABBCCDDEEFF").expect("restored");
    assert_eq!(restored.options().connect_wait_ms(), 3000);
    assert_eq!(
        store
            .get("0A1B2C3D4E07")
            .expect("restored")
            .options()
            .connect_wait_ms(),
        1500
    );

    let mut edited = parsed;
    edited[0]["connect_wait_ms"] = json!(9000);
    edited[1]["connect_wait_ms"] = json!(-5);
    restore(&mut remote, &edited.to_string())
        .await
        .expect("restored");
    for tv in store.all() {
        assert_eq!(tv.options().connect_wait_ms(), 1500, "{}", tv.id());
    }

    // A backup of an earlier version without the member.
    let mut older: Value = serde_json::from_str(&backup).expect("JSON");
    for tv in older.as_array_mut().expect("a list") {
        tv.as_object_mut()
            .expect("an object")
            .remove("connect_wait_ms");
    }
    restore(&mut remote, &older.to_string())
        .await
        .expect("restored");
    for tv in store.all() {
        assert_eq!(tv.options().connect_wait_ms(), 1500, "{}", tv.id());
    }
}

/// The reconnection settings of a TV (design D4 of the change reconnect-policy): kept through a
/// backup and a restore; out of range they are restored as their defaults, a maximum below the
/// initial delay as the initial delay, and the restore is not refused. Spec
/// `device-configuration` "Backup and restore", "A value out of range in a backup", "A maximum
/// below the initial delay in a backup".
#[tokio::test]
async fn the_reconnection_settings_are_kept_through_a_backup_and_a_restore() {
    let dir = TestDir::new();
    let (store, mut remote) = driver(&dir).await;
    let mut tvs = two_tvs();
    tvs[0].options_mut().set_reconnect(2000, 60_000, 15);
    store.devices().replace(tvs.clone()).await.expect("stored");
    let stored: Value = serde_json::from_str(&dir.read(FILE_NAME)).expect("JSON");
    assert_eq!(stored[0]["reconnect_initial_ms"], 2000);
    assert_eq!(stored[0]["reconnect_max_ms"], 60_000);
    assert_eq!(stored[0]["reconnect_factor"], 1.5);

    let backup = take_backup(&mut remote).await;
    let parsed: Value = serde_json::from_str(&backup).expect("JSON");
    assert_eq!(parsed[0]["reconnect_factor"], 1.5);
    store.devices().clear().await.expect("cleared");
    restore(&mut remote, &backup).await.expect("restored");
    let reconnect = |id: &str| {
        let options = *store.get(id).expect("restored").options();
        (
            options.reconnect_initial_ms(),
            options.reconnect_max_ms(),
            options.reconnect_factor_tenths(),
        )
    };
    assert_eq!(reconnect("AABBCCDDEEFF"), (2000, 60_000, 15));
    assert_eq!(reconnect("0A1B2C3D4E07"), (500, 5000, 20));

    let mut edited = parsed;
    edited[0]["reconnect_max_ms"] = json!(900_000);
    edited[0]["reconnect_factor"] = json!(8);
    edited[1]["reconnect_initial_ms"] = json!(3000);
    edited[1]["reconnect_max_ms"] = json!(2000);
    restore(&mut remote, &edited.to_string())
        .await
        .expect("restored");
    assert_eq!(reconnect("AABBCCDDEEFF"), (2000, 5000, 20));
    assert_eq!(reconnect("0A1B2C3D4E07"), (3000, 3000, 20));
}

/// The push-to-talk support of a TV is kept through a backup and a restore (design D17 of the
/// change voice-assistant).
#[tokio::test]
async fn the_push_to_talk_support_is_kept_through_a_backup_and_a_restore() {
    let dir = TestDir::new();
    let (store, mut remote) = driver(&dir).await;
    let mut tvs = two_tvs();
    tvs[0].set_supports_push_to_talk(true);
    store.devices().replace(tvs).await.expect("stored");
    let backup = take_backup(&mut remote).await;
    let parsed: Value = serde_json::from_str(&backup).expect("JSON");
    assert_eq!(parsed[0]["supports_push_to_talk"], true);
    store.devices().clear().await.expect("cleared");
    restore(&mut remote, &backup).await.expect("restored");
    assert!(
        store
            .get("AABBCCDDEEFF")
            .expect("restored")
            .supports_push_to_talk()
    );
    assert!(
        !store
            .get("0A1B2C3D4E07")
            .expect("restored")
            .supports_push_to_talk()
    );
}

/// Voice support and the versions of a TV are kept through a backup and a restore (design D4 of
/// the change voice-by-support).
#[tokio::test]
async fn the_voice_support_and_the_versions_are_kept_through_a_backup_and_a_restore() {
    let dir = TestDir::new();
    let (store, mut remote) = driver(&dir).await;
    let mut tvs = two_tvs();
    tvs[0].set_remote_service_version("7.1.1035172387");
    tvs[0].set_os_version("12");
    store.devices().replace(tvs.clone()).await.expect("stored");
    let backup = take_backup(&mut remote).await;
    let parsed: Value = serde_json::from_str(&backup).expect("JSON");
    assert_eq!(parsed[0]["supports_voice"], true);
    assert_eq!(parsed[0]["remote_service_version"], "7.1.1035172387");
    assert_eq!(parsed[0]["os_version"], "12");
    assert_eq!(parsed[1]["supports_voice"], false);
    assert_eq!(parsed[0].get("voice"), None, "the option is not written");
    store.devices().clear().await.expect("cleared");
    restore(&mut remote, &backup).await.expect("restored");
    assert_eq!(store.all(), tvs);
}

/// A backup of an earlier version has the voice option: on is restored as supporting voice, off
/// as not supporting it; neither is refused (design D3 of the change voice-by-support).
#[tokio::test]
async fn a_backup_with_the_voice_option_is_restored_as_voice_support() {
    let dir = TestDir::new();
    let (store, mut remote) = driver(&dir).await;
    let backup = json!([
        {
            "id": "AABBCCDDEEFF",
            "name": "Living room",
            "address": "192.0.2.20",
            "voice": true,
            "identity": {
                "certificate": fixture_text("v0.4-single", "androidtv_remote_cert.pem"),
                "key": fixture_text("v0.4-single", "androidtv_remote_key.pem"),
            },
        },
        {
            "id": "0A1B2C3D4E07",
            "name": "Bedroom",
            "address": "192.0.2.51",
            "voice": false,
        },
    ]);
    restore(&mut remote, &backup.to_string())
        .await
        .expect("restored");
    assert!(
        store
            .get("AABBCCDDEEFF")
            .expect("restored")
            .supports_voice()
    );
    assert!(
        !store
            .get("0A1B2C3D4E07")
            .expect("restored")
            .supports_voice()
    );
    let written = std::fs::read_to_string(dir.path().join("devices.json")).expect("stored");
    let written: Value = serde_json::from_str(&written).expect("JSON");
    assert_eq!(written[0]["supports_voice"], true);
    assert_eq!(written[1]["supports_voice"], false);
    assert_eq!(written[0].get("voice"), None);
}
