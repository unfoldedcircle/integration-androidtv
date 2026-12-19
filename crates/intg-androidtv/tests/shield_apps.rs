//! The SHIELD's app service of a TV (tasks 4.3 to 4.6 of the change shield-apps): the device
//! task against a network scripted in memory whose SHIELD connector reaches the simulated SHIELD
//! over TLS, the keeper with a data directory of its own, and the registry that removes a
//! pairing. Real time throughout: the SHIELD's connection is real I/O.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::fs;
use std::time::Duration;

use fake_tv::shield::{LaunchAnswer, app};
use intg_androidtv::device::commands::CommandError;
use intg_androidtv::device::registry::UNPAIR_LIMIT;
use intg_androidtv::device::task::SHIELD_COMMAND_LIMIT;
use intg_androidtv::shield::keeper;
use intg_androidtv::store::ShieldPairing;
use support::devices::{remote, shield_pairing, tv};
use support::shield::{A, BUILT_IN, OTHER, Running, TV, paired_tv};
use support::{TestDir, eventually};
use tokio::time::Instant;

/// Spec "kept across restarts", "read at every connection": the kept list is shown from the
/// start, before any connection; the SHIELD's list replaces it at the connection and is kept.
#[tokio::test]
async fn a_kept_list_is_shown_at_the_start_and_the_list_is_read_at_each_connection() {
    let data = TestDir::new();
    let dir = keeper::dir_of(data.path(), TV).expect("a plain name");
    fs::create_dir_all(&dir).expect("a directory");
    fs::write(
        dir.join(keeper::FILE_NAME),
        r#"{"version":1,"read":"2026-12-19T10:00:00Z","apps":[{"package":"com.plexapp.android","name":"Plex"}]}"#,
    )
    .expect("kept");
    let running = Running::start(data, |shield| vec![paired_tv(shield)]).await;
    running.wait_list("Plex").await;
    assert_eq!(running.shield.record().connections, 0, "no connection yet");

    let _remote = running.use_tv().await;
    running.wait_list(BUILT_IN).await;
    let kept = fs::read_to_string(running.kept()).expect("kept");
    assert!(kept.contains(r#""name":"Kodi""#), "{kept}");
    assert!(!kept.contains("http"), "no banner address: {kept}");

    // The next connection reads the list again.
    running.shield.set_apps(vec![app("org.xbmc.kodi", "Kodi")]);
    running.net.session(0).end();
    running.wait_list("Kodi").await;
    assert!(running.shield.record().connections >= 2);
    assert!(
        running
            .net
            .scripted_shield()
            .attempts()
            .iter()
            .all(|a| a == A)
    );
    running.stop().await;
}

/// Design D4: a damaged kept list is ignored, the built-in apps apply, and the SHIELD's list
/// replaces it at the connection.
#[tokio::test]
async fn a_damaged_kept_list_is_replaced_by_the_shields() {
    let data = TestDir::new();
    let dir = keeper::dir_of(data.path(), TV).expect("a plain name");
    fs::create_dir_all(&dir).expect("a directory");
    fs::write(dir.join(keeper::FILE_NAME), r#"{"version":1,"apps":"#).expect("damaged");
    let running = Running::start(data, |shield| vec![paired_tv(shield)]).await;
    running.wait_list("").await;
    let _remote = running.use_tv().await;
    running.wait_list(BUILT_IN).await;
    eventually("replaced", || {
        fs::read_to_string(running.kept()).is_ok_and(|kept| kept.contains("org.xbmc.kodi"))
    })
    .await;
    running.stop().await;
}

/// Spec "An app is installed", "An update reported as removed, then installed": one new list
/// after the quiet time.
#[tokio::test]
async fn reports_change_the_list_after_the_quiet_time() {
    let running = Running::paired().await;
    let _remote = running.use_tv().await;
    running.wait_list(BUILT_IN).await;
    let before = running.lists().len();
    let start = Instant::now();
    running
        .shield
        .report_app_replaced(app("com.netflix.ninja", "Netflix"));
    running
        .shield
        .report_app_added(app("com.plexapp.android", "Plex"));
    running.wait_list("Kodi,Netflix,Plex,YouTube").await;
    assert!(start.elapsed() >= Duration::from_secs(2), "the quiet time");
    assert_eq!(running.lists().len(), before + 1, "{:?}", running.lists());
    running.shield.report_app_removed("org.xbmc.kodi");
    running.wait_list("Netflix,Plex,YouTube").await;
    running.stop().await;
}

/// Design D5: through the SHIELD with its answer, and never also by the fallback.
#[tokio::test]
async fn a_launch_goes_to_the_shield_and_is_answered_by_its_result() {
    let running = Running::paired().await;
    let _remote = running.use_tv().await;
    running.wait_list(BUILT_IN).await;
    eventually("the SHIELD's service", || {
        running.shield.record().connections == 1
    })
    .await;

    assert_eq!(
        running
            .launch("com.netflix.ninja", Some("netflix://"))
            .await,
        Ok(())
    );
    // An app the SHIELD no longer has: "not found", and the list is read again.
    running.shield.set_apps(vec![app("org.xbmc.kodi", "Kodi")]);
    assert_eq!(
        running
            .launch("com.netflix.ninja", Some("netflix://"))
            .await,
        Err(CommandError::AppNotFound)
    );
    running.wait_list("Kodi").await;
    // No answer: "timeout" within the limit.
    running
        .shield
        .set_launch_answer("org.xbmc.kodi", LaunchAnswer::NoAnswer);
    let start = Instant::now();
    assert_eq!(
        running
            .launch("org.xbmc.kodi", Some("market://launch?id=org.xbmc.kodi"))
            .await,
        Err(CommandError::Timeout)
    );
    let took = start.elapsed();
    assert!(
        took >= SHIELD_COMMAND_LIMIT && took < SHIELD_COMMAND_LIMIT + Duration::from_secs(2),
        "{took:?}"
    );
    assert_eq!(
        running.shield.record().launches,
        ["com.netflix.ninja", "com.netflix.ninja", "org.xbmc.kodi"]
    );
    assert!(
        !running
            .net
            .record()
            .lines()
            .iter()
            .any(|line| line.starts_with("app ")),
        "no fallback: {:?}",
        running.net.record().lines()
    );
    running.stop().await;
}

/// Design D5, "The SHIELD's service never makes entities unavailable": without it, the remote
/// connection opens the fallback, or the launch is answered "service unavailable".
#[tokio::test]
async fn without_the_shields_service_a_launch_opens_its_fallback() {
    let running = Running::paired().await;
    running.shield.set_silent(true);
    let _remote = running.use_tv().await;
    eventually("connected", || {
        running
            .hooks
            .viewed
            .lines()
            .contains(&format!("{TV} connected Acme"))
    })
    .await;
    assert_eq!(
        running
            .launch("com.netflix.ninja", Some("netflix://"))
            .await,
        Ok(())
    );
    assert_eq!(
        running.launch("org.xbmc.kodi", Some("org.xbmc.kodi")).await,
        Ok(())
    );
    assert_eq!(
        running.launch("com.example.unknown", None).await,
        Err(CommandError::ShieldNotConnected)
    );
    let lines = running.net.record().lines();
    assert!(lines.contains(&"app netflix://".to_owned()), "{lines:?}");
    assert!(lines.contains(&"app org.xbmc.kodi".to_owned()), "{lines:?}");
    assert!(running.shield.record().launches.is_empty());
    assert!(
        !running
            .hooks
            .viewed
            .lines()
            .contains(&format!("{TV} ended")),
        "the remote connection stays"
    );
    running.stop().await;
}

/// Spec "The SHIELD forgot the pairing": marked once, and not tried again.
#[tokio::test]
async fn a_shield_that_forgot_the_pairing_is_marked_and_not_tried_again() {
    let running = Running::paired().await;
    running.shield.forget_identities();
    let _remote = running.use_tv().await;
    eventually("the mark", || {
        running
            .stored()
            .shield()
            .is_some_and(ShieldPairing::needs_pairing)
    })
    .await;
    let attempts = running.net.scripted_shield().attempts().len();
    assert_eq!(attempts, 1);
    // The remote connection is used as before.
    assert_eq!(
        running
            .launch("com.netflix.ninja", Some("netflix://"))
            .await,
        Ok(())
    );
    running.net.session(0).end();
    eventually("connected again", || {
        running.net.record().attempts.len() == 2
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(running.net.scripted_shield().attempts().len(), attempts);
    assert!(!running.stored().needs_pairing(), "only the SHIELD pairing");
    running.stop().await;
}

/// Spec "The SHIELD apps are turned off": no list, no connection; the SHIELD forgets the
/// pairing and the kept list is deleted (design D10).
#[tokio::test]
async fn a_pairing_turned_off_ends_the_list_and_is_removed_on_the_shield() {
    let running = Running::paired().await;
    let _remote = running.use_tv().await;
    running.wait_list(BUILT_IN).await;
    eventually("kept", || running.kept().exists()).await;
    running
        .store
        .devices()
        .update(TV, |tv| tv.set_shield(None))
        .await
        .expect("stored");
    running.wait_list("").await;
    let record = running.shield.wait_for(|record| record.unpairs == 1).await;
    assert_eq!(record.unpairs_without_certificate, 0);
    eventually("deleted", || {
        !running.kept().parent().expect("a directory").exists()
    })
    .await;
    eventually("closed", || running.shield.record().open == 0).await;
    running.stop().await;
}

/// Design D10: a removed TV has its pairing removed on the SHIELD and its kept list deleted; a
/// SHIELD that does not answer holds nothing up for longer than the limit.
#[tokio::test]
async fn a_removed_tv_has_its_pairing_removed_and_its_list_deleted() {
    let running = Running::start(TestDir::new(), |shield| {
        let mut other = tv(OTHER, A);
        other.set_shield(Some(shield_pairing(shield, "fedcba9876543210")));
        vec![paired_tv(shield), other]
    })
    .await;
    let _remote = remote(&running.driver, &[TV, OTHER]).await;
    running.wait_list(BUILT_IN).await;
    eventually("kept", || running.kept().exists()).await;
    running.store.devices().remove(TV).await.expect("removed");
    running.shield.wait_for(|record| record.unpairs == 1).await;
    eventually("deleted", || {
        !running.kept().parent().expect("a directory").exists()
    })
    .await;

    // A SHIELD that does not answer: the list goes anyway after the limit.
    let other = keeper::dir_of(running.data.path(), OTHER)
        .expect("a plain name")
        .join(keeper::FILE_NAME);
    eventually("kept", || other.exists()).await;
    running.shield.set_silent(true);
    let start = Instant::now();
    running
        .store
        .devices()
        .remove(OTHER)
        .await
        .expect("removed");
    for _ in 0..100 {
        if !other.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(!other.exists(), "deleted");
    assert!(start.elapsed() <= UNPAIR_LIMIT + Duration::from_secs(2));
    running.stop().await;
}

/// Design D10: at the start, the kept lists of TVs without a SHIELD pairing are deleted.
#[tokio::test]
async fn at_the_start_the_lists_of_tvs_without_a_pairing_are_deleted() {
    let data = TestDir::new();
    for id in [TV, OTHER, "0A1B2C3D4E03"] {
        let dir = keeper::dir_of(data.path(), id).expect("a plain name");
        fs::create_dir_all(&dir).expect("a directory");
        fs::write(dir.join(keeper::FILE_NAME), "{}").expect("kept");
    }
    let running = Running::start(data, |shield| vec![paired_tv(shield), tv(OTHER, A)]).await;
    let shield_dir = running.data.path().join(keeper::DIR_NAME);
    eventually("deleted", || {
        !shield_dir.join(OTHER).exists() && !shield_dir.join("0A1B2C3D4E03").exists()
    })
    .await;
    assert!(shield_dir.join(TV).exists());
    running.stop().await;
}
