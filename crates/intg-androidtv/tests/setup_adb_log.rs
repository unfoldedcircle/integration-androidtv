//! The log of a setup of ADB holds neither the key nor its public form (task 5.5 of the change
//! adb-features, design D14). Alone in its test program: the log of one thread is captured, and no
//! other test may meet the same log lines first without it.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::time::Duration;

use fake_tv::adb::{Dialog, SimulatedAdb};
use intg_androidtv::adb::setup::{OFFER_WAIT, SETUP_ADB};
use intg_androidtv::setup::flow;
use intg_androidtv::store::TvStore;
use serde_json::json;
use support::adb::{A, PORT, TV, key, knowing_no_key, secrets};
use support::devices::{pass, tv};
use support::setup::{Routed, tv_setup};
use support::{CapturedLog, TestDir, eventually};
use ucr_integration::Integration;
use ucr_integration::logging::Level;
use ucr_integration_testing::{SetupResult, SetupSession, SetupStep, TestRemote};

/// The next form, by its English title, or the result; the pages of the waits are passed over.
async fn next(setup: &mut SetupSession<'_>) -> Result<String, SetupResult> {
    loop {
        let step = tokio::time::timeout(Duration::from_secs(20), setup.next()).await;
        match step.expect("a step in time").expect("a step") {
            SetupStep::Page(page) if page.is_confirmation() => {}
            SetupStep::Page(page) => return Ok(page.title().to_owned()),
            SetupStep::Done(result) => return Err(result),
        }
    }
}

/// A port where nobody answers, a dialog nobody answers, one allowed without the tick, and one
/// allowed for good, at trace level.
#[tokio::test]
async fn the_log_of_a_setup_holds_no_part_of_the_key() {
    let log = CapturedLog::start();
    let handle = ucr_integration::logging::init_with_level(Level::Trace);
    let adb = SimulatedAdb::start(knowing_no_key()).await;
    let network = Routed::new();
    network.route_adb(A, PORT, &adb);
    let dir = TestDir::new();
    let (store, _) = TvStore::open(dir.path()).await.expect("a store");
    store
        .devices()
        .replace(vec![tv(TV, A)])
        .await
        .expect("stored");
    let integration = Integration::builder(intg_androidtv::metadata().expect("metadata"))
        .listen(([127, 0, 0, 1], 0))
        .mdns(false)
        .heartbeat(Duration::from_secs(3600), Duration::from_secs(7200))
        .setup(flow(tv_setup(&network, &store), handle))
        .bind()
        .await
        .expect("bind");
    let addr = integration.local_addr();
    let run = tokio::spawn(integration.run_until(std::future::pending::<()>()));

    let mut remote = TestRemote::connect(addr).await.expect("connect");
    let intro = json!({ "uc.expert": "true" });
    let mut setup = remote.start_setup(true, intro).await.expect("started");
    assert_eq!(next(&mut setup).await.as_deref(), Ok("Configuration mode"));
    let action = json!({ "uc.action": SETUP_ADB });
    setup.answer(action).await.expect("the action");
    assert_eq!(next(&mut setup).await.as_deref(), Ok("Set up ADB"));
    let nobody = json!({ "adb_port": "5556" });
    setup.answer(nobody).await.expect("answered");
    assert_eq!(next(&mut setup).await.as_deref(), Ok("Set up ADB"));
    let port = json!({ "adb_port": PORT.to_string() });
    setup.answer(port.clone()).await.expect("answered");
    eventually("the dialog", || adb.record().dialogs == 1).await;
    pass(OFFER_WAIT).await;
    assert_eq!(next(&mut setup).await.as_deref(), Ok("Set up ADB"));
    let allow = |always| Dialog::Allow {
        after: Duration::from_millis(100),
        always,
    };
    adb.set_dialog(allow(false));
    setup.answer(port).await.expect("answered");
    eventually("the second dialog", || adb.record().dialogs == 2).await;
    adb.set_dialog(allow(true));
    assert_eq!(next(&mut setup).await, Err(SetupResult::Completed));
    let member = store.get(TV).and_then(|tv| tv.adb().cloned());
    assert_eq!(member.map(|adb| adb.port()), Some(PORT));

    let text = log.text();
    for line in [
        "INFO message=ADB is to be set up",
        "INFO message=ADB is not set up yet",
        "INFO message=the ADB key was not allowed on the TV",
        "INFO message=the TV does not keep the ADB key",
        "INFO message=ADB is set up tv",
        "TRACE ",
    ] {
        assert!(text.contains(line), "{line:?} in {text}");
    }
    // What the TV was shown is the key of the tests, so its parts are what the log must not have.
    let shown = adb.record().public_keys;
    let public = key().public_form.split(' ').next().expect("the key");
    assert_eq!(shown.len(), 3);
    assert!(shown.iter().all(|form| form.starts_with(public)));
    for secret in secrets(key()) {
        assert!(!text.contains(secret), "a part of the key in the log");
    }
    assert!(!text.contains("BEGIN"), "PEM in the log");
    drop(log);
    run.abort();
}
