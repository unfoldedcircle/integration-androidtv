//! Capability `device-configuration`: the backup and the restore of the SDK's standard setup
//! carry the stored TVs with their pairings, also between versions of the driver.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

#![cfg(unix)]

mod support;

use intg_androidtv::metadata;
use intg_androidtv::store::{FILE_NAME, StoredIdentity, Tv, TvStore};
use serde_json::{Value, json};
use support::{TestDir, fixture_text};
use ucr_integration::Integration;
use ucr_integration::setup::{
    Candidate, DeviceSetup, DeviceSetupFlow, Search, SetupError, SetupUi,
};
use ucr_integration_testing::{RemoteSimulator, SetupResult, SetupSession, SetupStep};

/// A setup that finds and pairs nothing: these tests only back up and restore.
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
}

/// The driver with the store of `dir` and the standard setup, and a Remote connected to it.
async fn driver(dir: &TestDir) -> (TvStore, RemoteSimulator) {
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
    let remote = RemoteSimulator::connect(address).await.expect("connected");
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
    options.voice = true;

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
    remote: &'a mut RemoteSimulator,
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
async fn take_backup(remote: &mut RemoteSimulator) -> String {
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
async fn restore(remote: &mut RemoteSimulator, backup: &str) -> Result<(), String> {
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
    assert!(!tv.options().cast_volume && !tv.options().voice && !tv.options().internet_metadata);
    assert_eq!(tv.options().volume_step(), 10);
    assert!(!tv.needs_pairing());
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
