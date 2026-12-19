//! The log of the SHIELD's app service holds no secret and no banner address, and another
//! certificate of the SHIELD is a warning once per run (design D9, D12 of the change
//! shield-apps). Alone in its test program: the log of one thread is captured, and no
//! other test may meet the same log lines first without it.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use fake_tv::shield::app;
use intg_androidtv::store::ShieldPairing;
use support::shield::{BUILT_IN, CLIENT, Running, TV};
use support::{CapturedLog, eventually};

const OTHER_CERTIFICATE: &str = "the SHIELD presents another certificate than at its pairing";

/// Design D12: a connection, a list, reports and a launch at trace level write no key, no
/// certificate, no client identifier and no banner address.
#[tokio::test]
async fn the_log_holds_no_secret_and_no_banner_address() {
    let log = CapturedLog::start();
    let running = Running::paired().await;
    let pairing = running.stored().shield().cloned().expect("paired");
    let _remote = running.use_tv().await;
    running.wait_list(BUILT_IN).await;
    running
        .shield
        .report_app_added(app("com.plexapp.android", "Plex"));
    running.wait_list("Kodi,Netflix,Plex,YouTube").await;
    assert_eq!(
        running
            .launch("com.netflix.ninja", Some("netflix://"))
            .await,
        Ok(())
    );
    let text = log.text();
    assert!(
        text.contains("the SHIELD's app service is connected"),
        "{text}"
    );
    assert!(
        text.contains("the app list of the SHIELD was read"),
        "{text}"
    );
    // The protocol crate's lines at trace level are in it too.
    assert!(text.contains("TRACE message=shield sent="), "{text}");
    let stored = serde_json::to_value(&pairing).expect("JSON");
    let pem = |member: &str| stored[member].as_str().expect("a text").to_owned();
    for secret in [pem("certificate"), pem("key")] {
        for line in secret.lines().filter(|line| !line.starts_with("-----")) {
            assert!(!text.contains(line), "a line of the PEM text in the log");
        }
    }
    assert!(!text.contains(CLIENT), "the client identifier in the log");
    assert!(!text.contains("40123"), "a banner address in the log");
    assert!(!text.contains("BEGIN"), "PEM in the log");
    assert!(!text.contains(OTHER_CERTIFICATE), "{text}");

    // A pairing whose fingerprint is not the SHIELD's: a warning once per run, nothing else.
    let other = ShieldPairing::new(
        CLIENT,
        pem("certificate"),
        pem("key"),
        shield_remote::Fingerprint([9; 32]),
    );
    running
        .store
        .devices()
        .update(TV, |tv| tv.set_shield(Some(other)))
        .await
        .expect("stored");
    eventually("the warning", || log.text().contains(OTHER_CERTIFICATE)).await;
    let connections = running.shield.record().connections;
    running.net.session(0).end();
    eventually("connected again", || {
        running.shield.record().connections > connections
    })
    .await;
    assert_eq!(
        running
            .launch("com.netflix.ninja", Some("netflix://"))
            .await,
        Ok(())
    );
    let warnings = log.text().matches(OTHER_CERTIFICATE).count();
    assert_eq!(warnings, 1);
    assert!(
        log.text()
            .contains(&format!("WARN message={OTHER_CERTIFICATE}"))
    );
    drop(log);
    running.stop().await;
}
