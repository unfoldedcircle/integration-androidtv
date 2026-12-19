//! The log of a setup that pairs a SHIELD's apps holds no code, key, certificate or client
//! identifier (task 6.6 of the change shield-apps, design D12). Alone in its test program: the
//! log of one thread is captured, and no other test may meet the same log lines first without it.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::time::Duration;

use fake_tv::shield::{ShieldConfig, SimulatedShield};
use intg_androidtv::setup::flow;
use intg_androidtv::shield::setup::PAIR_SHIELD;
use intg_androidtv::store::{StoredIdentity, Tv, TvStore};
use serde_json::json;
use support::setup::{Routed, pooled, tv_setup};
use support::{CapturedLog, TestDir};
use ucr_integration::Integration;
use ucr_integration::logging::Level;
use ucr_integration_testing::{RemoteSimulator, SetupResult, SetupSession, SetupStep};

const A: &str = "192.0.2.1";
const LIVING: &str = "0A1B2C3D4E01";

/// The next page that is not the page of a wait, by its English title.
async fn next_page(setup: &mut SetupSession<'_>) -> String {
    loop {
        let step = tokio::time::timeout(Duration::from_secs(20), setup.next())
            .await
            .expect("a step in time")
            .expect("a step");
        match step {
            SetupStep::Page(page) if page.is_confirmation() => {}
            SetupStep::Page(page) => return page.title().to_owned(),
            SetupStep::Done(result) => panic!("the setup ended with {result:?}"),
        }
    }
}

#[tokio::test]
async fn the_codes_the_identity_and_the_client_identifier_appear_in_no_log_line() {
    let log = CapturedLog::start();
    let handle = ucr_integration::logging::init_with_level(Level::Trace);
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let network = Routed::new();
    network.route_shield(A, &shield);
    let identity = pooled(0);
    let mut tv = Tv::new(LIVING);
    tv.set_name("Living room");
    tv.set_address(A);
    tv.set_manufacturer("NVIDIA");
    tv.set_identity(Some(StoredIdentity::new(
        identity.certificate_pem,
        identity.key_pem,
    )));
    let dir = TestDir::new();
    let data = TestDir::new();
    let (store, _) = TvStore::open(dir.path()).await.expect("a store");
    store.devices().replace(vec![tv]).await.expect("stored");
    let setup = tv_setup(&network, &store).with_data_dir(data.path());
    let integration = Integration::builder(intg_androidtv::metadata().expect("metadata"))
        .listen(([127, 0, 0, 1], 0))
        .mdns(false)
        .heartbeat(Duration::from_secs(3600), Duration::from_secs(7200))
        .setup(flow(setup, handle))
        .bind()
        .await
        .expect("bind");
    let addr = integration.local_addr();
    let run = tokio::spawn(integration.run_until(std::future::pending::<()>()));

    let mut remote = RemoteSimulator::connect(addr).await.expect("connect");
    let mut setup = remote.start_setup(true, json!({})).await.expect("started");
    assert_eq!(next_page(&mut setup).await, "Configuration mode");
    setup
        .answer(json!({ "uc.action": PAIR_SHIELD }))
        .await
        .expect("the action");
    assert_eq!(next_page(&mut setup).await, "SHIELD code");
    let shown = shield.shown_code().expect("a code");
    let wrong = if shown == "731846" {
        "731847"
    } else {
        "731846"
    };
    setup
        .answer(json!({ "shield_code": wrong }))
        .await
        .expect("answered");
    assert_eq!(next_page(&mut setup).await, "SHIELD code");
    let code = shield.shown_code().expect("a new code");
    setup
        .answer(json!({ "shield_code": code }))
        .await
        .expect("answered");
    loop {
        match setup.next().await.expect("a step") {
            SetupStep::Done(result) => {
                assert_eq!(result, SetupResult::Completed);
                break;
            }
            SetupStep::Page(page) => assert!(page.is_confirmation(), "{}", page.title()),
        }
    }

    let pairing = store
        .get(LIVING)
        .and_then(|tv| tv.shield().cloned())
        .expect("paired");
    // The WebSocket library writes each raw frame of the Remote's connection at trace level,
    // with what the user entered; that is the transport's log, not the driver's (the SDK's own
    // message trace leaves out what the user entered). Everything else is checked.
    let text: String = log
        .text()
        .lines()
        .filter(|line| !line.contains("log.target=\"tungstenite::"))
        .map(|line| format!("{line}\n"))
        .collect();
    assert!(text.contains("the SHIELD's apps are paired"), "{text}");
    assert!(text.contains("the SHIELD did not take the code"), "{text}");
    assert!(text.contains("the SHIELD is paired for its apps"), "{text}");
    assert!(text.contains("the SHIELD's apps are read"), "{text}");
    // The protocol crate's lines at trace level are in it too.
    assert!(text.contains("TRACE message=shield sent="), "{text}");
    for value in [shown.as_str(), wrong, code.as_str(), pairing.client_id()] {
        let lines: Vec<&str> = text.lines().filter(|line| line.contains(value)).collect();
        assert!(lines.is_empty(), "{value} in the log: {lines:#?}");
    }
    let stored = serde_json::to_value(&pairing).expect("JSON");
    for member in ["certificate", "key"] {
        let pem = stored[member].as_str().expect("a text");
        for line in pem.lines().filter(|line| !line.starts_with("-----")) {
            assert!(!text.contains(line), "a line of the PEM text in the log");
        }
    }
    assert!(!text.contains("BEGIN"), "PEM in the log");
    drop(log);
    run.abort();
}
