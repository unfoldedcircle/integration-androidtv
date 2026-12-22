//! What the keeper of ADB's lists logs, and that it logs no name of an app or an input (design D14 of
//! the change adb-features, task 4.2). Alone in its test program: the log of one thread is captured,
//! and no other test may meet the same log lines first without it.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::fs;

use fake_tv::adb::AdbConfig;
use fake_tv::adb::helper::{HelperConfig, HelperFault};
use support::adb::{
    ALL_ANSWERS, TV, asked, has_inputs, helper, keep, kept, pass_connected, readings, use_tv_set,
};
use support::adb_keeper::{MINUTE, SECOND, Tv, exiting, not_greeting, settle};
use support::devices::pass;
use support::{CapturedLog, TestDir, eventually};

/// A damaged file, lists that are read, a file that cannot be written, a helper that is given up, one
/// that cannot run and one that is left out, at trace level.
#[tokio::test]
async fn the_log_tells_what_happened_and_no_name() {
    let log = CapturedLog::start();
    let count = |part: &str| log.text().matches(part).count();

    // A damaged file, with a name where the parser quotes it.
    let data = TestDir::new();
    let damaged = r#"{"version":1,"read":"2026-12-19T10:00:00Z","apps":"Verysecret"}"#;
    keep(&data, TV, damaged);
    let mut tv = Tv::start(AdbConfig::default(), data, false).await;
    let ignored = "WARN message=the kept lists of the TV are ignored tv=\"0A1B2C3D4E01\" reason=it is damaged: Data error at line 1 column 62";
    eventually("the warning", || count(ignored) == 1).await;

    // A list that changed: how many apps and inputs, once.
    has_inputs(&tv.adb);
    tv.adb.set_helper(helper(&["Kodi", "Verysecret"]));
    tv.connect().await;
    tv.wait(&format!("{ALL_ANSWERS}|Kodi,Verysecret")).await;
    tv.wait_kept("inputs_from").await;
    let changed = "INFO message=the lists of the TV changed tv=\"0A1B2C3D4E01\" apps=2 inputs=4";
    assert_eq!(count(changed), 1);
    tv.keeper.read_again();
    tv.wait_for("a second reading", |record| readings(record) == 2)
        .await;
    settle().await;
    assert_eq!(count("the lists of the TV changed"), 1);

    // A TV that is used again while the helper owes an answer: the event is taken at once.
    let used = "DEBUG message=the TV is used again: its lists are read again";
    pass(SECOND).await;
    settle().await;
    tv.adb.set_helper_fault(Some(HelperFault::NoAnswers));
    tv.keeper.read_again();
    tv.wait_for("the question", |record| asked(record, "apps") == 3)
        .await;
    for is_used in [false, true] {
        use_tv_set(&tv.adb, is_used);
        pass(SECOND).await;
        settle().await;
    }
    assert_eq!((count(used), readings(&tv.adb.record())), (1, 3));
    tv.adb.set_helper_fault(None);
    tv.wait_for("the reading after it", |record| {
        readings(record) == 4 && asked(record, "apps") == 4
    })
    .await;
    settle().await;

    // A file that cannot be written: one warning per reading.
    let dir = kept(&tv.data, TV);
    let dir = dir.parent().expect("a directory");
    fs::remove_dir_all(dir).expect("deleted");
    fs::write(dir, "in the way").expect("written");
    tv.adb.set_helper(helper(&["Kodi", "Verysecret", "Arte"]));
    tv.keeper.read_again();
    let not_kept = "WARN message=the lists of the TV cannot be kept tv=\"0A1B2C3D4E01\" error=";
    eventually("the warning", || count(not_kept) == 1).await;
    pass_connected(MINUTE).await;
    settle().await;
    assert_eq!(count(not_kept), 1, "not tried again by itself");

    // The end of the connection is told once, and is no end of the helper that counts.
    let ends = || count("the helper program of the TV ended tv=");
    assert_eq!(ends(), 0);
    tv.adb.close_connections();
    let lost = "DEBUG message=the ADB connection ended: nothing more is asked on it";
    eventually("the end", || count(lost) == 1).await;
    pass(MINUTE).await;
    settle().await;
    assert!(ends() <= 1, "{} ends", ends());
    assert_eq!(count(lost), 1);
    assert_eq!(count("it is off until ADB is connected again"), 0);
    tv.disconnect();

    // A helper that ends again and again.
    tv.adb.set_helper(HelperConfig {
        fault: Some(exiting(137)),
        ..helper(&["Kodi"])
    });
    let given_up = "INFO message=the helper program of the TV ended too often: it is off until ADB is connected again tv=\"0A1B2C3D4E01\" ends=4 exit_code=137";
    let ended =
        "DEBUG message=the helper program of the TV ended tv=\"0A1B2C3D4E01\" exit_code=137";
    tv.connect().await;
    for ends in 1..=4 {
        eventually("the end", || count(ended) == ends).await;
        assert_eq!(count(given_up), usize::from(ends == 4), "{ends} ends");
        pass(5 * SECOND).await;
    }
    tv.disconnect();

    // One that cannot run. Its error text is not for the log.
    tv.adb.set_helper_fault(Some(not_greeting(71)));
    tv.connect().await;
    let off = "INFO message=the helper program does not run on the TV: it is off until ADB is connected again tv=\"0A1B2C3D4E01\" error=";
    eventually("off", || count(off) == 1).await;

    // One whose start ends the connection, and the connection that ends without it, too.
    tv.disconnect();
    tv.adb.set_helper_fault(Some(HelperFault::NoGreeting));
    let left_out = "INFO message=the ADB connection ended at each start of the helper program: it is left out until ADB is set up again tv=\"0A1B2C3D4E01\" ends=3";
    for ends in 1..=3 {
        let runs = tv.runs();
        tv.connect().await;
        tv.wait_runs(runs + 1).await;
        assert_eq!(count(left_out), 0, "{ends}");
        tv.lose().await;
        settle().await;
    }
    assert_eq!(count(left_out), 1);
    tv.connect().await;
    tv.lose().await;
    settle().await;
    assert_eq!(count(left_out), 1, "once");

    let text = log.text();
    assert!(text.contains("TRACE "), "the crate's lines, too: {text}");
    for name in [
        "Kodi",
        "Verysecret",
        "Arte",
        "Console",
        "HDMI 1",
        "HDMI 2",
        "an invented reason",
    ] {
        assert!(!text.contains(name), "{name:?} in {text}");
    }
}
