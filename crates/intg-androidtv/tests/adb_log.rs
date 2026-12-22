//! The log of ADB holds neither the key nor its public form, and no name of an app or an input
//! (design D14 of the change adb-features, tasks 3.6 and 4.2). Alone in its test program: the log of
//! one thread is captured, and no other test may meet the same log lines first without it.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use adb_client::ErrorKind;
use adb_client::core::launch::input_command;
use adb_client::launch::{InputMethod, TvApp};
use fake_tv::adb::Script;
use intg_androidtv::device::commands::{AdbCommand, Command};
use intg_androidtv::store::Adb;
use support::adb::{
    ALL_ANSWERS, PORT, Running, TV, TestKey, allowing, has_inputs, helper, input_id, key,
    open_netflix, other_key,
};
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

/// A connection, the lists, a command, a key the TV refuses, and the removal at trace level; the
/// lines of D14 are there.
#[tokio::test]
async fn the_log_holds_neither_the_key_nor_a_name() {
    let log = CapturedLog::start();
    let running = Running::with(allowing()).await;
    running
        .net
        .report_product("TPV", "2021/22 Philips UHD Android TV");
    has_inputs(&running.adb);
    running.adb.set_helper(helper(&["Verysecret"]));
    let _remote = running.connected().await;
    let lists = format!("{ALL_ANSWERS}|Verysecret");
    running.wait_lists(&lists).await;
    let command = "am start -n 'com.netflix.ninja/com.netflix.ninja.MainActivity' \
                   -a android.intent.action.MAIN -c android.intent.category.LEANBACK_LAUNCHER";
    running
        .adb
        .set_command(command, Script::output("Starting\n"));
    assert_eq!(running.send(open_netflix()).await, Ok(()));
    // An input, shown in the way of its TV.
    let philips = InputMethod::TvApp(TvApp::Philips);
    let command = input_command(&input_id(2), philips).expect("a command");
    running
        .adb
        .set_command(&command, Script::output("Starting\n"));
    let console = Command::Adb(AdbCommand::ShowInput {
        id: input_id(2),
        port: Some(1),
        fallback: None,
    });
    assert_eq!(running.send(console).await, Ok(()));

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
        "DEBUG message=asked the TV for the input tv=\"0A1B2C3D4E01\" method=TvApp(Philips)",
        "INFO message=the lists of the TV changed",
        "DEBUG message=the helper program runs on the TV",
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
    for name in ["Verysecret", "Console", "HDMI 2"] {
        assert!(!text.contains(name), "{name:?} in the log");
    }
    drop(log);
    running.stop().await;
}
