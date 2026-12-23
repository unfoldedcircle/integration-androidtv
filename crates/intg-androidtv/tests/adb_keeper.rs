//! The keeper of ADB's lists (tasks 4.2 and 4.3 of the change adb-features) against the simulated
//! ADB device, without the device task: when the helper program is started again, which lists are
//! read, published and kept, and what stays when an answer is missing. The connection is real I/O;
//! long times are skipped. What it logs is in `adb_keeper_log.rs`.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::fs;
use std::time::Duration;

use adb_client::core::query::{input_labels, inputs};
use adb_client::helper::ANSWER_TIME;
use fake_tv::adb::helper::{
    HelperCapability, HelperConfig, HelperFault, HelperForeground, HelperMissing,
};
use fake_tv::adb::{AdbConfig, AdbRecord, Script};
use intg_androidtv::adb::keeper::STOP_LIMIT;
use support::adb::{
    ALL_ANSWERS, OF_THE_HELPER_ALONE, OF_THE_SHELL_ALONE, TV, WITHOUT_THE_HELPER,
    WITHOUT_THE_LABELS, asked, has_inputs, helper, keep, kept, pass_connected, readings,
    use_tv_set, user_set,
};
use support::adb_keeper::{LIST, MINUTE, SECOND, Tv, exiting, not_greeting, settle};
use support::devices::pass;
use support::{TestDir, eventually};
use tokio::time::Instant;

// --- The lists -----------------------------------------------------------------------------------

/// Spec "A new app": all three answers are joined, published once and kept; a later reading with the
/// same answers publishes and writes nothing.
#[tokio::test]
async fn the_lists_are_read_at_the_connection_published_once_and_kept() {
    let tv = Tv::read(helper(&["Plex", "Kodi"])).await;
    let expected = format!("{ALL_ANSWERS}|Kodi,Plex");
    assert_eq!(tv.published(), std::slice::from_ref(&expected));
    tv.wait_kept(r#""inputs_from":["helper","shell","labels"]"#)
        .await;
    let file = tv.kept().expect("kept");
    for part in [
        r#"{"package":"com.example.kodi","name":"Kodi","activity":"com.example.kodi.Main"}"#,
        r#""name":"Console","port":1}"#,
    ] {
        assert!(file.contains(part), "{part} in {file}");
    }

    // A write would bring the file back.
    fs::remove_file(kept(&tv.data, TV)).expect("deleted");
    tv.keeper.read_again();
    tv.wait_for("a second reading", |record| {
        readings(record) == 2 && asked(record, "apps") == 2 && asked(record, "inputs") == 2
    })
    .await;
    settle().await;
    assert_eq!(tv.published(), [expected]);
    assert_eq!(tv.kept(), None, "not written");
    assert_eq!(tv.runs(), 1);
    tv.assert_no_violation();
}

/// Spec "A new app": the next connection reads the lists again.
#[tokio::test]
async fn the_next_connection_reads_the_lists_again() {
    let mut tv = Tv::read(helper(&["Plex", "Kodi"])).await;
    tv.disconnect();
    settle().await;
    assert_eq!(
        tv.lists(),
        format!("{ALL_ANSWERS}|Kodi,Plex"),
        "without ADB they stay"
    );
    tv.adb.set_helper(helper(&["Plex", "Kodi", "Arte"]));
    tv.connect().await;
    tv.wait(&format!("{ALL_ANSWERS}|Arte,Kodi,Plex")).await;
    tv.wait_kept("Arte").await;
    assert_eq!(tv.published().len(), 2);
}

/// Spec "Driver restart": the kept lists are there before any connection.
#[tokio::test]
async fn the_kept_lists_are_there_after_a_restart_before_a_connection() {
    let tv = Tv::read(helper(&["Plex", "Kodi"])).await;
    tv.wait_kept("Kodi").await;
    let connections = tv.adb.record().connections;
    let tv = tv.restart().await;
    tv.wait(&format!("{ALL_ANSWERS}|Kodi,Plex")).await;
    assert_eq!(tv.adb.record().connections, connections);
}

/// Spec "Damaged file": the lists are read again, and the file is replaced, also by those of a TV
/// that has nothing to tell.
#[tokio::test]
async fn a_damaged_file_is_replaced() {
    for (with_helper, lists) in [(true, format!("{ALL_ANSWERS}|Kodi")), (false, "|".into())] {
        let data = TestDir::new();
        keep(&data, TV, r#"{"version":1,"apps":"#);
        let mut tv = Tv::start(AdbConfig::default(), data, false).await;
        settle().await;
        assert_eq!(tv.lists(), "|");
        if with_helper {
            has_inputs(&tv.adb);
            tv.adb.set_helper(helper(&["Kodi"]));
        }
        tv.connect().await;
        tv.wait(&lists).await;
        tv.wait_kept(r#""version":1,"read":"#).await;
    }
}

/// Spec "A new app on a connection that stays": an app installed during a standby is in the list
/// once the TV is used again, and not before.
#[tokio::test]
async fn an_app_installed_during_a_standby_is_listed_after_it() {
    let tv = Tv::read(helper(&["Plex", "Kodi"])).await;
    // The helper looks once a second.
    pass(SECOND).await;
    settle().await;
    use_tv_set(&tv.adb, false);
    pass(SECOND).await;
    settle().await;
    let mut installed = helper(&["Plex", "Kodi", "Arte"]);
    installed.foreground = installed.foreground.in_standby();
    tv.adb.set_helper(installed);
    pass_connected(MINUTE).await;
    settle().await;
    assert_eq!(readings(&tv.adb.record()), 1, "nothing is read in standby");

    use_tv_set(&tv.adb, true);
    pass(SECOND).await;
    tv.wait(&format!("{ALL_ANSWERS}|Arte,Kodi,Plex")).await;
    let record = tv.adb.record();
    assert_eq!((record.connections, readings(&record)), (1, 2));

    // Another app in front is no standby.
    let front = HelperForeground::app("com.example.arte", "x.Main");
    tv.adb.change_helper(front);
    pass(SECOND).await;
    settle().await;
    assert_eq!(readings(&tv.adb.record()), 2);
    tv.assert_no_violation();
}

/// Spec "A standby of a TV without the helper": the device task tells the end of a standby. It counts
/// only while no helper runs that tells it itself, and once.
#[tokio::test]
async fn the_end_of_a_standby_the_device_task_tells_counts_without_the_helper() {
    let mut tv = Tv::start(AdbConfig::default(), TestDir::new(), false).await;
    has_inputs(&tv.adb);
    // Before a connection: it reads the lists itself.
    tv.keeper.used_again();
    settle().await;
    tv.connect().await;
    tv.wait(&format!("{WITHOUT_THE_HELPER}|")).await;
    settle().await;
    assert_eq!(readings(&tv.adb.record()), 1);
    tv.keeper.used_again();
    tv.keeper.read_again();
    tv.wait_for("a second reading", |record| readings(record) == 2)
        .await;
    settle().await;
    assert_eq!(readings(&tv.adb.record()), 2, "one for both");

    // A helper that cannot tell it.
    let mut config = helper(&["Kodi"]);
    config.missing = vec![(HelperCapability::Foreground, HelperMissing::NoPermission)];
    let tv = Tv::read_from(config, "Kodi").await;
    tv.keeper.used_again();
    tv.wait_for("a second reading", |record| asked(record, "apps") == 2)
        .await;

    // One that tells it, and one that ended in the standby and is started again after it.
    let tv = Tv::read(helper(&["Plex", "Kodi"])).await;
    pass(SECOND).await;
    settle().await;
    use_tv_set(&tv.adb, false);
    pass(SECOND).await;
    settle().await;
    tv.keeper.used_again();
    settle().await;
    assert_eq!(readings(&tv.adb.record()), 1, "it tells it itself");
    tv.end_helper(137).await;
    use_tv_set(&tv.adb, true);
    tv.keeper.used_again();
    tv.wait_for("a second reading", |record| readings(record) == 2)
        .await;
    pass(5 * SECOND).await;
    tv.wait_for("the questions", |record| asked(record, "apps") == 2)
        .await;
    pass(SECOND).await;
    settle().await;
    let record = tv.adb.record();
    assert_eq!((tv.runs(), readings(&record)), (2, 2), "not once more");
}

/// A list that came with the helper is not asked for on a timer.
#[tokio::test]
async fn nothing_is_read_on_a_timer() {
    let tv = Tv::read(helper(&["Plex", "Kodi"])).await;
    let watches = |record: &AdbRecord| asked(record, "watch media=1 foreground=1");
    tv.wait_for("the watch", |record| watches(record) == 1)
        .await;
    let streams = tv.adb.record().streams.len();
    pass_connected(5 * MINUTE).await;
    let record = tv.adb.record();
    assert_eq!(record.streams.len(), streams);
    assert_eq!((asked(&record, "apps"), asked(&record, "inputs")), (1, 1));
    assert_eq!(
        watches(&record),
        1,
        "what the TV shows and plays is asked for once"
    );
    assert_eq!(record.helpers_running(), 1);
}

/// Any number of requests while the lists are read are one more reading, which starts when the
/// first is done.
#[tokio::test]
async fn requests_during_a_reading_are_one_more_reading() {
    let tv = Tv::read(helper(&["Plex", "Kodi"])).await;
    tv.adb.set_helper_fault(Some(HelperFault::NoAnswers));
    for _ in 0..5 {
        tv.keeper.read_again();
        settle().await;
    }
    assert_eq!(readings(&tv.adb.record()), 2, "the third waits");
    tv.adb.set_helper_fault(None);
    tv.wait_for("a third reading", |record| {
        readings(record) == 3 && asked(record, "apps") == 3
    })
    .await;
    settle().await;
    assert_eq!(readings(&tv.adb.record()), 3);
}

// --- A TV that cannot run the helper ---------------------------------------------------------------

/// Spec "A TV without the helper gets its inputs": the shell's inputs with the user's names, no app,
/// and nothing is asked for afterwards.
#[tokio::test]
async fn a_tv_without_the_helper_has_the_inputs_of_its_shell() {
    for config in [
        AdbConfig::default(),
        AdbConfig::default().without_shell_v2(),
    ] {
        let mut tv = Tv::start(config, TestDir::new(), false).await;
        has_inputs(&tv.adb);
        tv.connect().await;
        tv.wait(&format!("{WITHOUT_THE_HELPER}|")).await;
        tv.wait_kept(r#""inputs_from":["shell","labels"]"#).await;
        let streams = tv.adb.record().streams.len();
        pass_connected(2 * MINUTE).await;
        assert_eq!(tv.adb.record().streams.len(), streams, "no polling");

        // The user names another input: the next connection tells it, still without the helper.
        user_set(&tv.adb, &[(2, "Console"), (3, "Box")], &[]);
        tv.disconnect();
        tv.connect().await;
        tv.wait("Console,Box,HDMI 3,HDMI 4,Composite|").await;
        tv.assert_no_violation();
    }
}

/// A helper that runs but cannot tell the inputs or the apps of this TV.
#[tokio::test]
async fn a_function_the_helper_lacks_is_an_answer_that_is_missing() {
    let mut config = helper(&["Kodi"]);
    let missing = HelperMissing::NoPermission;
    config.missing = vec![
        (HelperCapability::Inputs, missing),
        (HelperCapability::Foreground, missing),
    ];
    let mut tv = Tv::start(AdbConfig::default(), TestDir::new(), false).await;
    has_inputs(&tv.adb);
    tv.adb.set_helper(config);
    tv.connect().await;
    tv.wait(&format!("{WITHOUT_THE_HELPER}|Kodi")).await;
    assert_eq!(tv.runs(), 1);
    assert_eq!(tv.adb.record().helpers_running(), 1, "it stays");
}

// --- When an answer is missing ---------------------------------------------------------------------

/// The names of the TV and the user stay, and the input the user hid stays hidden, whichever answer
/// fails at the next connection; also after a restart, when only the file tells what they came
/// from.
#[tokio::test]
async fn an_answer_that_fails_takes_nothing_away() {
    let full = format!("{ALL_ANSWERS}|Kodi,Plex");
    let failed = || Script::answer("", "Can't find service\n", 20);
    for restarted in [false, true] {
        for missing in ["the helper", "the inputs", "the labels", "everything"] {
            let mut tv = Tv::read(helper(&["Plex", "Kodi"])).await;
            tv.wait_kept("Kodi").await;
            tv.disconnect();
            if restarted {
                tv = tv.restart().await;
                tv.wait(&full).await;
            }
            let published = tv.published().len();
            let everything = missing == "everything";
            if missing == "the helper" || everything {
                tv.adb.set_helper_fault(Some(not_greeting(71)));
            }
            if missing == "the inputs" || everything {
                tv.adb.set_command(inputs::QUERY.command, failed());
            }
            if missing == "the labels" || everything {
                tv.adb.set_command(input_labels::QUERY.command, failed());
            }
            let before = readings(&tv.adb.record());
            tv.connect().await;
            tv.wait_for("the reading", |record| {
                let done = |command: &str| {
                    let stream = record.stream_of(command);
                    stream.is_some_and(|stream| stream.exit_code.is_some())
                };
                readings(record) == before + 1
                    && done(inputs::QUERY.command)
                    && done(input_labels::QUERY.command)
                    && record.helper_runs().count() == 2
            })
            .await;
            settle().await;
            assert_eq!(tv.lists(), full, "without {missing}, {restarted}");
            assert_eq!(tv.published().len(), published, "without {missing}");
        }
    }
}

/// A TV whose first reading lacks an answer has what the others tell, and more once it is there.
#[tokio::test]
async fn an_answer_that_comes_later_completes_the_inputs() {
    let mut tv = Tv::start(AdbConfig::default(), TestDir::new(), false).await;
    has_inputs(&tv.adb);
    let failed = Script::answer("", "Can't find service\n", 20);
    tv.adb.set_command(input_labels::QUERY.command, failed);
    tv.connect().await;
    tv.wait(&format!("{OF_THE_SHELL_ALONE}|")).await;

    tv.adb.set_helper(helper(&["Kodi"]));
    tv.disconnect();
    tv.connect().await;
    tv.wait(&format!("{WITHOUT_THE_LABELS}|Kodi")).await;

    user_set(&tv.adb, &[(2, "Console")], &[4]);
    tv.keeper.read_again();
    tv.wait(&format!("{ALL_ANSWERS}|Kodi")).await;
    assert_eq!(tv.published().len(), 3);
}

/// Apps are never replaced by none: a helper that names no app did not read them.
#[tokio::test]
async fn a_list_without_an_app_replaces_none() {
    let tv = Tv::read(helper(&["Plex", "Kodi"])).await;
    tv.adb.set_helper(helper(&[]));
    tv.keeper.read_again();
    tv.wait_for("a second reading", |record| asked(record, "apps") == 2)
        .await;
    settle().await;
    assert_eq!(tv.lists(), format!("{ALL_ANSWERS}|Kodi,Plex"));
}

// --- The restarts of the helper --------------------------------------------------------------------

/// Spec "The helper is started again with a limit", the first row: 5 s after its end, whatever its
/// exit code. The lists are not read again for it.
#[tokio::test]
async fn a_helper_that_ended_is_started_again_after_5_seconds() {
    let tv = Tv::read(helper(&["Plex", "Kodi"])).await;
    for (runs, exit_code) in [(1, 137), (2, 70)] {
        tv.end_helper(exit_code).await;
        pass(4 * SECOND).await;
        settle().await;
        assert_eq!(tv.runs(), runs, "not yet");
        pass(SECOND).await;
        tv.runs_now(runs + 1).await;
    }
    // It tells the use of the TV again.
    let watches = |record: &AdbRecord| asked(record, "watch media=1 foreground=1");
    tv.wait_for("the watch", |record| watches(record) == 3)
        .await;
    settle().await;
    let record = tv.adb.record();
    assert_eq!((readings(&record), asked(&record, "apps")), (1, 1));
    assert_eq!(tv.published().len(), 1, "the lists stay meanwhile");
    tv.assert_no_violation();
}

/// Exit code 69: Android's system process is gone, and takes a while to come back. Before the
/// greeting as well.
#[tokio::test]
async fn after_exit_code_69_it_is_started_again_after_30_seconds() {
    for before_the_greeting in [false, true] {
        let mut tv = Tv::start(AdbConfig::default(), TestDir::new(), false).await;
        has_inputs(&tv.adb);
        tv.adb.set_helper(helper(&["Kodi"]));
        if before_the_greeting {
            tv.adb.set_helper_fault(Some(not_greeting(69)));
        }
        tv.connect().await;
        tv.wait_runs(1).await;
        tv.end_helper(69).await;
        pass_connected(29 * SECOND).await;
        settle().await;
        assert_eq!(tv.runs(), 1, "not yet");
        pass(SECOND).await;
        tv.runs_now(2).await;
        tv.wait(&format!("{ALL_ANSWERS}|Kodi")).await;
    }
}

/// The second row: off after the fourth end in a row, until the next connection. The inputs come
/// from the shell.
#[tokio::test]
async fn the_fourth_end_in_a_row_leaves_it_off_until_the_next_connection() {
    let mut tv = Tv::start(AdbConfig::default(), TestDir::new(), false).await;
    has_inputs(&tv.adb);
    tv.adb.set_helper(HelperConfig {
        fault: Some(exiting(137)),
        ..helper(&["Kodi"])
    });
    tv.connect().await;
    for runs in 1..=4 {
        tv.wait_runs(runs).await;
        tv.wait_for("the end", |record| record.helpers_running() == 0)
            .await;
        settle().await;
        pass(5 * SECOND).await;
    }
    tv.adb.set_helper_fault(None);
    pass_connected(15 * MINUTE).await;
    settle().await;
    assert_eq!(tv.runs(), 4);
    assert_eq!(tv.lists(), format!("{WITHOUT_THE_HELPER}|"));

    tv.disconnect();
    tv.connect().await;
    tv.wait(&format!("{ALL_ANSWERS}|Kodi")).await;
    assert_eq!(tv.runs(), 5);
}

/// The second row: a helper that ran for 10 minutes starts a new count, and one that ran for less
/// does not.
#[tokio::test]
async fn a_helper_that_ran_for_10_minutes_starts_a_new_count() {
    for (ran, goes_on) in [(10 * MINUTE, true), (9 * MINUTE, false)] {
        let tv = Tv::read(helper(&["Plex", "Kodi"])).await;
        for runs in 1..=3 {
            tv.end_helper(137).await;
            pass(5 * SECOND).await;
            tv.wait_runs(runs + 1).await;
        }
        tv.wait_for("it runs", |record| record.helpers_running() == 1)
            .await;
        settle().await;
        pass_connected(ran).await;
        // The fourth end, or the first of a new count.
        tv.end_helper(137).await;
        pass_connected(MINUTE).await;
        settle().await;
        assert_eq!(tv.runs(), if goes_on { 5 } else { 4 }, "after {ran:?}");
    }
}

/// The third row: unavailable, and exit code 71 also after the greeting, leave it off until the
/// next connection.
#[tokio::test]
async fn a_helper_that_cannot_run_is_not_tried_again_on_the_connection() {
    // The crate itself writes the file again once for an exit code that is not the helper's own.
    for (fault, starts) in [
        (not_greeting(1), 1),
        (not_greeting(71), 1),
        (exiting(71), 1),
    ] {
        let mut tv = Tv::start(AdbConfig::default(), TestDir::new(), false).await;
        has_inputs(&tv.adb);
        tv.adb.set_helper(HelperConfig {
            fault: Some(fault.clone()),
            ..helper(&["Kodi"])
        });
        tv.connect().await;
        tv.wait(&format!("{WITHOUT_THE_HELPER}|")).await;
        tv.adb.set_helper_fault(None);
        pass_connected(2 * MINUTE).await;
        // A reading does not start it either.
        tv.keeper.read_again();
        tv.wait_for("a reading", |record| readings(record) == 2)
            .await;
        settle().await;
        assert_eq!(tv.runs(), starts, "{fault:?}");
        assert_eq!(tv.lists(), format!("{WITHOUT_THE_HELPER}|"));

        tv.disconnect();
        tv.connect().await;
        tv.wait(&format!("{ALL_ANSWERS}|Kodi")).await;
        assert_eq!(tv.runs(), starts + 1);
    }
}

/// The last row: a connection that ends starts nothing again. The keeper is not told here, as when
/// the device task has something else to do.
#[tokio::test]
async fn the_end_of_the_connection_starts_nothing_again() {
    let tv = Tv::read(helper(&["Plex", "Kodi"])).await;
    tv.adb.close_connections();
    tv.wait_for("closed", |record| record.open == 0).await;
    settle().await;
    tv.keeper.read_again();
    pass(15 * MINUTE).await;
    settle().await;
    let record = tv.adb.record();
    assert_eq!((record.connections, record.helper_runs().count()), (1, 1));
    assert_eq!(readings(&record), 1);
}

/// A TV set whose helper starts and does not greet.
async fn without_a_greeting() -> Tv {
    let tv = Tv::start(AdbConfig::default(), TestDir::new(), false).await;
    has_inputs(&tv.adb);
    tv.adb.set_helper(HelperConfig {
        fault: Some(HelperFault::NoGreeting),
        ..helper(&["Kodi"])
    });
    tv
}

/// Connects `times` times, and each time the connection ends while the helper is being started: by
/// the TV if it is `lost`, else by the driver.
async fn end_at_the_start(tv: &mut Tv, times: usize, lost: bool) {
    for _ in 0..times {
        let runs = tv.runs();
        tv.connect().await;
        tv.wait_runs(runs + 1).await;
        settle().await;
        if lost {
            tv.lose().await;
        } else {
            tv.disconnect();
            tv.wait_for("closed", |record| record.open == 0).await;
        }
        settle().await;
    }
}

/// Spec "The start of the helper ends the connection": left out after the third time, for as long as
/// the connections last, until ADB is set up again.
#[tokio::test]
async fn a_helper_whose_start_ends_three_connections_is_left_out() {
    let mut tv = without_a_greeting().await;
    end_at_the_start(&mut tv, 3, true).await;
    assert_eq!(tv.published(), [] as [&str; 0]);
    for _ in 0..3 {
        tv.connect().await;
        tv.wait(&format!("{WITHOUT_THE_HELPER}|")).await;
        settle().await;
        tv.lose().await;
    }
    assert_eq!(tv.runs(), 3);

    tv.adb.set_helper_fault(None);
    tv.keeper.set_up_again();
    tv.connect().await;
    tv.wait(&format!("{ALL_ANSWERS}|Kodi")).await;
    assert_eq!(tv.runs(), 4);
}

/// What does not count: a connection the driver ends, and one that ends after the helper greeted
/// starts a new count, as one that ends without the helper does.
#[tokio::test]
async fn only_the_starts_that_end_connections_in_a_row_count() {
    let mut tv = without_a_greeting().await;
    end_at_the_start(&mut tv, 2, true).await;
    end_at_the_start(&mut tv, 4, false).await;
    assert_eq!(tv.runs(), 6, "the driver ended them");

    tv.adb.set_helper_fault(None);
    tv.connect().await;
    tv.wait(&format!("{ALL_ANSWERS}|Kodi")).await;
    tv.lose().await;
    settle().await;
    tv.adb.set_helper_fault(Some(HelperFault::NoGreeting));
    end_at_the_start(&mut tv, 3, true).await;
    assert_eq!(tv.runs(), 10, "a new count after a helper that greeted");

    // The connection ends without the helper, too: it is not the reason.
    tv.adb.set_command(inputs::QUERY.command, Script::Endless);
    tv.connect().await;
    tv.wait_for("the reading", |record| readings(record) == 11)
        .await;
    tv.lose().await;
    settle().await;
    assert_eq!(tv.runs(), 10);
    has_inputs(&tv.adb);
    tv.adb.set_helper(helper(&["Plex"]));
    tv.connect().await;
    tv.wait(&format!("{ALL_ANSWERS}|Plex")).await;
    assert_eq!(tv.runs(), 11);
}

/// The device task lets go of a connection that is still open: the helper ends, and nothing is asked
/// on it any more.
#[tokio::test]
async fn a_connection_the_keeper_loses_is_not_used_further() {
    let tv = Tv::read(helper(&["Plex", "Kodi"])).await;
    tv.keeper.disconnected();
    tv.wait_for("the end", |record| record.helpers_running() == 0)
        .await;
    tv.keeper.read_again();
    pass_connected(MINUTE).await;
    settle().await;
    let record = tv.adb.record();
    assert_eq!((record.open, tv.runs(), readings(&record)), (1, 1, 1));
    assert_eq!(tv.lists(), format!("{ALL_ANSWERS}|Kodi,Plex"));
}

// --- A slow TV, and an end in the middle -----------------------------------------------------------

/// A helper that ends while it is asked: the inputs of the shell meanwhile, and the next one is
/// asked for what is missing, and only for that.
#[tokio::test]
async fn a_helper_that_ends_while_a_list_is_read_is_asked_again_when_it_runs() {
    let mut tv = Tv::start(AdbConfig::default(), TestDir::new(), false).await;
    has_inputs(&tv.adb);
    tv.adb.set_helper(HelperConfig {
        fault: Some(HelperFault::NoAnswers),
        ..helper(&["Kodi"])
    });
    tv.connect().await;
    tv.wait_for("the questions", |record| {
        asked(record, "apps") == 1 && asked(record, "inputs") == 1
    })
    .await;
    settle().await;
    assert_eq!(tv.published(), [] as [&str; 0], "the helper may answer yet");
    tv.end_helper(137).await;
    tv.wait(&format!("{WITHOUT_THE_HELPER}|")).await;
    pass(5 * SECOND).await;
    tv.wait(&format!("{ALL_ANSWERS}|Kodi")).await;
    let record = tv.adb.record();
    assert_eq!(readings(&record), 1, "the shell answered already");
    assert_eq!((asked(&record, "apps"), asked(&record, "inputs")), (2, 2));
    tv.assert_no_violation();
}

/// The same with lists of an earlier connection: they stay until the next helper answers.
#[tokio::test]
async fn lists_there_are_stay_while_a_helper_ends_and_starts_again() {
    let tv = Tv::read(helper(&["Plex", "Kodi"])).await;
    tv.adb.set_helper(HelperConfig {
        fault: Some(HelperFault::NoAnswers),
        ..helper(&["Arte"])
    });
    tv.keeper.read_again();
    tv.wait_for("the questions", |record| {
        asked(record, "apps") == 2 && asked(record, "inputs") == 2
    })
    .await;
    tv.end_helper(137).await;
    assert_eq!(tv.published().len(), 1);
    pass(5 * SECOND).await;
    tv.wait(&format!("{ALL_ANSWERS}|Arte")).await;
    assert_eq!(tv.published().len(), 2);
}

/// A connection that ends while a list is read: what it told so far is dropped, the lists and the
/// file stay, and the next connection reads them. Whether the keeper is told first or sees it.
#[tokio::test]
async fn a_connection_that_ends_while_a_list_is_read_changes_nothing() {
    for told in [true, false] {
        let data = TestDir::new();
        keep(&data, TV, LIST);
        let mut tv = Tv::start(AdbConfig::default(), data, false).await;
        tv.wait("Kept|Kodi").await;
        has_inputs(&tv.adb);
        tv.adb.set_helper(HelperConfig {
            fault: Some(HelperFault::NoAnswers),
            ..helper(&["Arte"])
        });
        tv.connect().await;
        tv.wait_for("the shell's answers", |record| {
            let stream = record.stream_of(inputs::QUERY.command);
            stream.is_some_and(|stream| stream.exit_code.is_some()) && asked(record, "apps") == 1
        })
        .await;
        settle().await;
        if told {
            tv.disconnect();
        } else {
            tv.adb.close_connections();
        }
        tv.wait_for("closed", |record| record.open == 0).await;
        settle().await;
        pass(MINUTE).await;
        settle().await;
        assert_eq!(tv.lists(), "Kept|Kodi");
        assert_eq!(tv.published(), ["Kept|Kodi"]);
        assert_eq!(tv.kept().as_deref(), Some(LIST));

        tv.adb.set_helper_fault(None);
        tv.connect().await;
        tv.wait(&format!("{ALL_ANSWERS}|Arte")).await;
    }
}

/// The same between two answers of a TV without the helper, where only the question sees the end: what
/// the first answer told would lack the user's names.
#[tokio::test]
async fn a_connection_that_ends_between_two_answers_tells_nothing() {
    let mut tv = Tv::start(AdbConfig::default(), TestDir::new(), false).await;
    has_inputs(&tv.adb);
    tv.adb
        .set_command(input_labels::QUERY.command, Script::Endless);
    tv.connect().await;
    tv.wait_for("the first answer", |record| {
        let stream = record.stream_of(inputs::QUERY.command);
        stream.is_some_and(|stream| stream.exit_code.is_some())
    })
    .await;
    settle().await;
    tv.adb.close_connections();
    tv.wait_for("closed", |record| record.open == 0).await;
    settle().await;
    assert_eq!(tv.published(), [] as [&str; 0]);
    assert_eq!(tv.kept(), None);
}

/// The TV goes to standby and is used again, several times, while a list is read: one more reading,
/// after the first is done. (`adb_keeper_log.rs` shows that the events are taken meanwhile.)
#[tokio::test]
async fn standbys_that_end_while_a_list_is_read_are_one_more_reading() {
    let tv = Tv::read(helper(&["Plex", "Kodi"])).await;
    pass(SECOND).await;
    settle().await;
    tv.adb.set_helper_fault(Some(HelperFault::NoAnswers));
    tv.keeper.read_again();
    tv.wait_for("the question", |record| asked(record, "apps") == 2)
        .await;
    // Within the 30 s the crate gives a question.
    for step in 0..13 {
        use_tv_set(&tv.adb, step % 2 == 1);
        pass(SECOND).await;
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    use_tv_set(&tv.adb, true);
    pass(SECOND).await;
    settle().await;
    assert_eq!(readings(&tv.adb.record()), 2, "one at a time");
    tv.adb.set_helper(helper(&["Arte"]));
    tv.wait_for("the reading after the standby", |record| {
        readings(record) == 3 && asked(record, "apps") == 3
    })
    .await;
    tv.wait(&format!("{ALL_ANSWERS}|Arte")).await;
    settle().await;
    let record = tv.adb.record();
    assert_eq!(readings(&record), 3);
    assert_eq!(
        asked(&record, "watch media=1 foreground=1"),
        1,
        "no event was missed"
    );
    assert_eq!(tv.runs(), 1);
}

/// A TV that answers nothing holds the keeper's end up no moment, and nothing of it goes on.
#[tokio::test]
async fn a_silent_tv_does_not_hold_the_end_of_the_keeper_up() {
    let mut tv = Tv::start(AdbConfig::default(), TestDir::new(), false).await;
    tv.adb.set_command(inputs::QUERY.command, Script::Endless);
    tv.adb
        .set_command(input_labels::QUERY.command, Script::Endless);
    tv.adb.set_helper(HelperConfig {
        fault: Some(HelperFault::NoGreeting),
        ..helper(&["Kodi"])
    });
    tv.connect().await;
    tv.wait_runs(1).await;
    let Tv {
        keeper,
        adb,
        client: _client,
        ..
    } = tv;
    let start = Instant::now();
    keeper.stop().await;
    assert!(start.elapsed() < STOP_LIMIT / 4, "{:?}", start.elapsed());
    // The connection is the device task's: what the keeper asked on it is given up.
    let given_up = |record: &AdbRecord| {
        record.open == 1
            && record
                .streams
                .iter()
                .all(|stream| stream.closed_by.is_some())
    };
    eventually("given up", || given_up(&adb.record())).await;
}

/// A reading of a TV that answers nothing ends by itself, and the keeper goes on.
#[tokio::test]
async fn a_reading_without_an_answer_ends() {
    let mut tv = Tv::start(AdbConfig::default(), TestDir::new(), false).await;
    tv.adb.set_command(inputs::QUERY.command, Script::Endless);
    tv.adb
        .set_command(input_labels::QUERY.command, Script::Endless);
    tv.adb.set_helper(HelperConfig {
        fault: Some(HelperFault::NoAnswers),
        ..helper(&["Kodi"])
    });
    tv.connect().await;
    tv.wait_for("the questions", |record| asked(record, "apps") == 1)
        .await;
    pass_connected(ANSWER_TIME + SECOND).await;
    settle().await;
    assert_eq!(tv.adb.record().helpers_running(), 0, "the crate ended it");
    has_inputs(&tv.adb);
    tv.adb.set_helper_fault(None);
    pass(5 * SECOND).await;
    tv.wait(&format!("{OF_THE_HELPER_ALONE}|Kodi")).await;
    tv.keeper.read_again();
    tv.wait(&format!("{ALL_ANSWERS}|Kodi")).await;
}

// --- A SHIELD paired for its apps ------------------------------------------------------------------

/// Spec "A SHIELD paired for its apps keeps the SHIELD's list": the apps are not asked for. When the
/// pairing goes while ADB stays, they are read at once; when it comes, they go, also from the file.
#[tokio::test]
async fn the_apps_of_a_paired_shield_are_not_read() {
    let mut tv = Tv::start(AdbConfig::default(), TestDir::new(), true).await;
    has_inputs(&tv.adb);
    tv.adb.set_helper(helper(&["Kodi"]));
    tv.connect().await;
    tv.wait(&format!("{ALL_ANSWERS}|")).await;
    tv.keeper.read_again();
    tv.wait_for("a second reading", |record| asked(record, "inputs") == 2)
        .await;
    settle().await;
    assert_eq!(asked(&tv.adb.record(), "apps"), 0);

    tv.keeper.follow_shield(false);
    tv.wait(&format!("{ALL_ANSWERS}|Kodi")).await;
    tv.wait_kept("com.example.kodi").await;
    let record = tv.adb.record();
    assert_eq!((asked(&record, "apps"), asked(&record, "inputs")), (1, 2));

    tv.keeper.follow_shield(true);
    tv.wait(&format!("{ALL_ANSWERS}|")).await;
    eventually("the file", || {
        tv.kept()
            .is_some_and(|kept| !kept.contains("com.example.kodi"))
    })
    .await;
}

/// The pairing goes, and in the same moment another reading is asked for.
#[tokio::test]
async fn a_pairing_that_goes_with_a_request_loses_neither() {
    let mut tv = Tv::start(AdbConfig::default(), TestDir::new(), true).await;
    has_inputs(&tv.adb);
    tv.connect().await;
    tv.wait(&format!("{WITHOUT_THE_HELPER}|")).await;
    settle().await;
    tv.keeper.follow_shield(false);
    tv.keeper.read_again();
    tv.wait_for("a second reading", |record| readings(record) == 2)
        .await;
}

/// Apps that were kept before the TV was paired for the SHIELD's are not shown.
#[tokio::test]
async fn kept_apps_of_a_paired_shield_are_left_out() {
    let data = TestDir::new();
    keep(&data, TV, LIST);
    let tv = Tv::start(AdbConfig::default(), data, true).await;
    tv.wait("Kept|").await;
    settle().await;
    assert_eq!(tv.published(), ["Kept|"]);
}

// --- The file --------------------------------------------------------------------------------------

/// A file that cannot be written costs the lists nothing and is tried again with the next reading.
#[tokio::test]
async fn a_file_that_cannot_be_written_is_tried_again_after_the_next_reading() {
    let data = TestDir::new();
    // In the way of the directory.
    data.write("adb", "x");
    let mut tv = Tv::start(AdbConfig::default(), data, false).await;
    has_inputs(&tv.adb);
    tv.adb.set_helper(helper(&["Kodi"]));
    tv.connect().await;
    tv.wait(&format!("{ALL_ANSWERS}|Kodi")).await;
    settle().await;
    assert_eq!(tv.kept(), None);
    fs::remove_file(tv.data.file("adb")).expect("deleted");
    tv.keeper.read_again();
    tv.wait_kept("Kodi").await;
}

/// The TV loses ADB, and the keeper reads on because the device task has something else to do: a
/// list that arrives then is not written, and leaves no directory behind.
#[tokio::test]
async fn a_list_that_arrives_after_adb_is_gone_is_not_kept() {
    for removed in [false, true] {
        let tv = Tv::read(helper(&["Plex", "Kodi"])).await;
        tv.wait_kept("Kodi").await;
        let devices = tv.store.devices();
        if removed {
            devices.remove(TV).await.expect("removed");
        } else {
            let changed = devices.update(TV, |tv| tv.set_adb(None)).await;
            changed.expect("stored");
        }
        // The job of the registry.
        let dir = tv.data.file("adb").join(TV);
        fs::remove_dir_all(&dir).expect("deleted");
        tv.adb.set_helper(helper(&["Arte"]));
        tv.keeper.read_again();
        tv.wait(&format!("{ALL_ANSWERS}|Arte")).await;
        settle().await;
        assert!(!dir.exists());
        let Tv { keeper, .. } = tv;
        keeper.stop().await;
        assert!(!dir.exists());
    }
}

/// The last lists are kept also when the keeper is stopped right after they were read.
#[tokio::test]
async fn a_stop_right_after_a_reading_keeps_the_lists() {
    let tv = Tv::read(helper(&["Plex", "Kodi"])).await;
    let tv = tv.restart().await;
    assert!(tv.kept().is_some_and(|kept| kept.contains("Kodi")));
}
