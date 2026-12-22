//! The log of ADB holds neither the key nor its public form (design D14 of the change
//! adb-features, task 3.6). Alone in its test program: the log of one thread is captured, and no
//! other test may meet the same log lines first without it.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use adb_client::ErrorKind;
use fake_tv::adb::Script;
use intg_androidtv::store::Adb;
use support::adb::{PORT, Running, TV, TestKey, allowing, key, open_netflix, other_key};
use support::{CapturedLog, eventually};

/// Every part of the key and of its public form that would tell it.
fn secrets(key: &TestKey) -> Vec<&str> {
    let pem = key.pem.lines().filter(|line| !line.starts_with("-----"));
    let public = key.public_form.split(' ').next().expect("the key");
    // The public form is one long text: a cut one counts, too.
    let parts = public.as_bytes().chunks(32);
    let parts = parts.map(|part| std::str::from_utf8(part).expect("ASCII"));
    pem.chain(parts).filter(|part| part.len() >= 16).collect()
}

/// A connection, a command, a key the TV refuses, and the removal at trace level; the lines of D14
/// are there.
#[tokio::test]
async fn the_log_holds_neither_the_key_nor_its_public_form() {
    let log = CapturedLog::start();
    let running = Running::with(allowing()).await;
    let _remote = running.connected().await;
    let command = "am start -n 'com.netflix.ninja/com.netflix.ninja.MainActivity' \
                   -a android.intent.action.MAIN -c android.intent.category.LEANBACK_LAUNCHER";
    running
        .adb
        .set_command(command, Script::output("Starting\n"));
    assert_eq!(running.send(open_netflix()).await, Ok(()));

    // Another key, which the TV does not know.
    running
        .set_adb(Some(Adb::new(other_key().pem.clone(), PORT)))
        .await;
    running.tries().failed(ErrorKind::NotAuthorised).await;
    eventually("marked", || running.is_marked()).await;

    // A TV nobody reaches, with the first key again; then off.
    running.tries().answer(support::devices::AdbAnswer::Refuse);
    running
        .set_adb(Some(Adb::new(key().pem.clone(), PORT)))
        .await;
    running.tries().failed(ErrorKind::ConnectionFailed).await;
    let tried = running.tries().tries().len();
    eventually("a second failure", || {
        let tries = running.tries().tries();
        tries.len() > tried && tries.last().is_some_and(|last| last.result.is_some())
    })
    .await;
    running.set_adb(None).await;
    let not_deleted = "the driver's file on the TV was not deleted";
    eventually("the removal", || log.text().contains(not_deleted)).await;

    let text = log.text();
    for line in [
        "INFO message=ADB is connected",
        "WARN message=the TV does not know the ADB key",
        "INFO message=ADB cannot be reached",
        "DEBUG message=ADB cannot be reached",
        "INFO message=ADB of the TV is turned off",
        "DEBUG message=ADB command",
    ] {
        assert!(text.contains(line), "{line:?} in {text}");
    }
    assert!(text.contains(TV), "{text}");
    // The protocol crate's lines at trace level are in it, too.
    assert!(text.contains("TRACE "), "{text}");
    for key in [key(), other_key()] {
        for secret in secrets(key) {
            assert!(!text.contains(secret), "a part of the key in the log");
        }
    }
    assert!(!text.contains("BEGIN"), "PEM in the log");
    drop(log);
    running.stop().await;
}
