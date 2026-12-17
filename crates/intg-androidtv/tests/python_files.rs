//! Capability `device-configuration`: a file of the Python driver is kept while a TV uses it, and
//! deleted when none does any more, `config.json` with the last one.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

#![cfg(unix)]

mod support;

use intg_androidtv::metadata;
use intg_androidtv::store::{FILE_NAME, StoredIdentity, Tv, TvStore};
use serde_json::json;
use support::{TestDir, eventually};
use ucr_integration::Integration;
use ucr_integration::setup::{
    Candidate, DeviceSetup, DeviceSetupFlow, Search, SetupError, SetupUi,
};
use ucr_integration_testing::{RemoteSimulator, SetupResult, SetupStep};

/// The fixture with two imported TVs, each with its own identity files.
const FIXTURE: &str = "v0.5-profiles";
const FIRST: &str = "0A1B2C3D4E02";
const SECOND: &str = "0A1B2C3D4E03";

fn files_of(id: &str) -> [String; 2] {
    [
        format!("androidtv_{id}_remote_cert.pem"),
        format!("androidtv_{id}_remote_key.pem"),
    ]
}

/// A PKCS#8 identity, as a pairing of this driver stores it.
fn new_identity() -> StoredIdentity {
    let generated = androidtv_remote::Identity::generate("test").expect("an identity");
    StoredIdentity::new(generated.certificate_pem, generated.key_pem)
}

/// The fixture imported on a copy, with a file of another name beside it.
async fn imported() -> (TestDir, TvStore) {
    let dir = TestDir::fixture(FIXTURE);
    dir.write("other.pem", "not the Python driver's");
    let (store, _) = TvStore::open(dir.path()).await.expect("opened");
    assert_eq!(store.all().len(), 2);
    (dir, store)
}

/// The names of the files `dir` should hold: every file of the fixture but `gone`, with
/// `devices.json` and `other.pem`.
fn all_but(gone: &[String]) -> Vec<String> {
    let mut names: Vec<String> = ["config.json", "devices.json", "other.pem"]
        .into_iter()
        .map(str::to_owned)
        .chain(files_of(FIRST))
        .chain(files_of(SECOND))
        .filter(|name| !gone.contains(name))
        .collect();
    names.sort();
    names
}

/// Spec "A removed TV".
#[tokio::test]
async fn a_removed_tv_takes_its_files() {
    let (dir, store) = imported().await;
    let config = dir.read("config.json");
    assert!(store.devices().remove(FIRST).await.expect("removed"));
    let expected = all_but(&files_of(FIRST));
    eventually("the removed TV's files are deleted", || {
        dir.files() == expected
    })
    .await;
    assert_eq!(dir.read("config.json"), config);
}

/// Spec "A TV paired again".
#[tokio::test]
async fn a_tv_paired_again_no_longer_uses_its_files() {
    let (dir, store) = imported().await;
    let before = store.get(FIRST).expect("imported");
    let identity = new_identity();
    let paired = store
        .devices()
        .update(FIRST, |tv| tv.set_identity(Some(identity.clone())))
        .await;
    assert!(paired.expect("stored"));
    let expected = all_but(&files_of(FIRST));
    eventually("the files of the TV paired again are deleted", || {
        dir.files() == expected
    })
    .await;

    // Its other data stays, and the record no longer names the files.
    let tv = store.get(FIRST).expect("still configured");
    assert_eq!(tv.identity(), Some(&identity));
    assert!(tv.python_files().is_empty());
    assert_eq!(
        (tv.name(), tv.address(), tv.options()),
        (before.name(), before.address(), before.options())
    );
    let stored: Vec<Tv> = serde_json::from_str(&dir.read(FILE_NAME)).expect("stored");
    assert!(stored[0].python_files().is_empty());
}

/// Spec "A TV added in the Rust driver".
#[tokio::test]
async fn removing_a_tv_paired_in_this_driver_deletes_no_python_file() {
    let (dir, store) = imported().await;
    let mut tv = Tv::new("0A1B2C3D4EFF");
    tv.set_identity(Some(new_identity()));
    store.devices().add_or_update(tv).await.expect("added");
    assert!(
        store
            .devices()
            .remove("0A1B2C3D4EFF")
            .await
            .expect("removed")
    );
    // The changes are handled in order: once the files of the next removal are gone, the
    // first removal was handled too.
    assert!(store.devices().remove(SECOND).await.expect("removed"));
    let expected = all_but(&files_of(SECOND));
    eventually("the second TV's files are deleted", || {
        dir.files() == expected
    })
    .await;
}

/// A setup that offers the configured TVs and pairs the chosen one again with a new identity,
/// as a reset of the standard setup does.
struct PairsAgain(TvStore);

impl DeviceSetup for PairsAgain {
    type Device = Tv;
    type Found = Tv;

    async fn discover(&self, _: &Search) -> Result<Vec<Candidate<Tv>>, SetupError> {
        let found = self.0.all().into_iter();
        Ok(found
            .map(|tv| Candidate::new(tv.id().to_owned(), tv.name().to_owned(), tv))
            .collect())
    }

    async fn pair(&self, _: &mut SetupUi, mut tv: Tv) -> Result<Tv, SetupError> {
        tv.set_identity(Some(new_identity()));
        tv.set_needs_pairing(false);
        Ok(tv)
    }

    fn merge(&self, before: Option<&Tv>, stored: &Tv, edited: Tv) -> Tv {
        Tv::merge(before, stored, edited)
    }
}

/// Spec "Reset", through the reset of the SDK's standard setup: one TV is removed, the other
/// paired again, in one write.
#[tokio::test]
async fn a_reset_leaves_no_file_of_the_python_driver() {
    let (dir, store) = imported().await;
    let flow = DeviceSetupFlow::new(PairsAgain(store.clone()), store.devices().clone());
    let integration = Integration::builder(metadata().expect("metadata"))
        .listen(([127, 0, 0, 1], 0))
        .mdns(false)
        .setup(flow)
        .bind()
        .await
        .expect("bound");
    let address = integration.local_addr();
    tokio::spawn(integration.run_until(std::future::pending::<()>()));
    let mut remote = RemoteSimulator::connect(address).await.expect("connected");

    let mut setup = remote
        .start_setup(true, json!({ "uc.expert": "false" }))
        .await
        .expect("a setup");
    setup
        .expect_page("Configuration mode")
        .await
        .expect("the menu");
    setup
        .answer(json!({ "uc.action": "reset" }))
        .await
        .expect("answered");
    let SetupStep::Page(choice) = setup.next().await.expect("a page") else {
        panic!("no choice");
    };
    assert_eq!(choice.items("uc.choice"), [FIRST, SECOND]);
    setup
        .answer(json!({ "uc.choice": SECOND }))
        .await
        .expect("answered");
    assert_eq!(
        setup.expect_result().await.expect("a result"),
        SetupResult::Completed
    );

    eventually("every file of the Python driver is deleted", || {
        dir.files() == ["devices.json", "other.pem"]
    })
    .await;
    let tvs = store.all();
    assert_eq!(tvs.len(), 1);
    assert_eq!(tvs[0].id(), SECOND);
    assert_eq!(tvs[0].name(), "Bedroom TV");
    assert!(tvs[0].python_files().is_empty());
    tvs[0].identity().expect("paired").load().expect("it loads");
}
