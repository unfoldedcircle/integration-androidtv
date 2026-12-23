//! ADB of a TV (tasks 3.3 to 3.5 of the change adb-features): the device task and the registry
//! against a network scripted in memory whose ADB connector reaches the simulated ADB device. The
//! connection of ADB is real I/O; long times are skipped.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::time::Duration;

use adb_client::ErrorKind;
use adb_client::core::helper::install;
use adb_client::core::launch::{Category, app_command, input_command};
use adb_client::launch::{InputKey, InputMethod, TvApp};
use androidtv_remote::keycode::Direction;
use fake_tv::adb::{AdbConfig, ClosedBy, Script};
use fake_tv::banners::Banner;
use fake_tv::shield::{ShieldConfig, SimulatedShield};
use intg_androidtv::device::commands::{AdbCommand, Command, CommandError};
use intg_androidtv::device::registry::{ADB_REMOVAL_LIMIT, REMOVAL_JOBS, UNPAIR_LIMIT};
use intg_androidtv::device::task::ADB_COMMAND_LIMIT;
use intg_androidtv::shield::keeper;
use intg_androidtv::store::Adb;
use support::adb::{
    A, OTHER, PORT, Running, TV, adb_tv, allowing, asking_for_tls, keep, kept, key, knowing_no_key,
    open_netflix, other_key, pass_connected,
};
use support::devices::{
    AdbAnswer, Driver, ScriptedNetwork, pass, push, remote, shield_pairing, states, tv,
};
use support::{TestDir, eventually};
use tokio::time::Instant;
use ucr_integration::artwork::{ArtworkSource, Image};
use ucr_integration::entity;
use ucr_integration_testing::TestRemote;

const MINUTE: Duration = Duration::from_secs(60);

/// Lets the driver do what it would do now, before a test looks that nothing happened.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(50)).await;
}

// --- 3.3: the connection -------------------------------------------------------------------------

/// Spec "Remote wakes up": at the TV's address and the stored port, by
/// the stored key, which is not offered; a Remote in standby closes it.
#[tokio::test]
async fn adb_is_connected_while_the_remote_connection_is_up() {
    let running = Running::with(allowing()).await;
    settle().await;
    assert_eq!(running.tries().tries().len(), 0, "nobody uses the TV");
    let mut remote = running.connected().await;
    let tries = running.tries().tries();
    assert_eq!((tries[0].address.as_str(), tries[0].port), (A, PORT));
    let record = running.adb.record();
    assert_eq!((record.connections, record.signatures_accepted), (1, 1));
    assert_eq!(record.public_keys, Vec::<String>::new());

    remote
        .send_event("enter_standby", None)
        .await
        .expect("sent");
    running.adb.wait_for(|record| record.open == 0).await;
    remote.send_event("exit_standby", None).await.expect("sent");
    running.tries().connected(2).await;
    assert_eq!(running.adb.record().dialogs, 0);

    // The driver stops: ADB is closed.
    let Running { ref adb, .. } = running;
    assert_eq!(adb.record().open, 1);
    running.stop().await;
}

/// Spec "A TV that starts ADB late": without an end, one delay apart, at least 5 s in the end; the
/// entities stay available, nothing is marked, and the TV is found within one delay.
#[tokio::test]
async fn a_tv_that_answers_after_six_minutes_is_connected() {
    let running = Running::unreachable(allowing()).await;
    let mut remote = remote(&running.driver, &[TV]).await;
    running.tries().failed(ErrorKind::ConnectionFailed).await;
    tokio::time::pause();
    let start = running.tries().tries()[0].at;
    let six_minutes = |tries: &Vec<support::devices::AdbTry>| {
        tries
            .last()
            .is_some_and(|last| last.at >= start + 6 * MINUTE)
    };
    let tries = running.tries().wait_within(7 * MINUTE, six_minutes).await;
    running.answer();
    tokio::time::resume();
    assert!(tries.len() > 60, "{}", tries.len());
    let gaps = tries.windows(2).map(|pair| pair[1].at - pair[0].at);
    assert!(gaps.max() <= Some(Duration::from_millis(5100)));
    assert!(!running.is_marked());

    // The wait that runs when the TV answers is one delay at most.
    pass(Duration::from_secs(5)).await;
    running.tries().connected(1).await;
    assert_eq!(states(&mut remote).await, [], "ADB is not in the states");
    assert_eq!(push(&mut remote, TV).await, 200);
    assert_eq!(running.net.record().attempts.len(), 1);
    running.stop().await;
}

/// Spec "The TV ends the connection" in its standby: no attempt until the TV is on, and one at once
/// then. The remote connection stays.
#[tokio::test]
async fn a_connection_reset_in_standby_is_opened_when_the_tv_is_on() {
    let running = Running::with(allowing()).await;
    let mut remote = running.connected().await;
    running.report_power(0, false).await;
    running.adb.close_connections();
    running.adb.wait_for(|record| record.open == 0).await;
    settle().await;
    pass(30 * MINUTE).await;
    settle().await;
    assert_eq!(running.tries().tries().len(), 1, "nothing is tried");
    assert_eq!(states(&mut remote).await, []);

    running.report_power(0, true).await;
    running.tries().connected(2).await;
    assert_eq!(running.net.record().attempts.len(), 1);
    running.stop().await;
}

/// While the TV is on, a lost connection is opened again after the delay.
#[tokio::test]
async fn a_connection_lost_while_the_tv_is_on_is_opened_again() {
    let running = Running::with(allowing()).await;
    let mut remote = running.connected().await;
    running.adb.close_connections();
    running.tries().connected(2).await;
    assert_eq!(states(&mut remote).await, []);
    assert!(!running.is_marked());
    running.stop().await;
}

/// Spec "The TV keeps the connection": the connection of before the standby takes the command.
#[tokio::test]
async fn a_connection_kept_in_standby_is_used_further() {
    let running = Running::with(allowing()).await;
    running
        .adb
        .set_command(&netflix(), Script::output(STARTING));
    let _remote = running.connected().await;
    running.report_power(0, false).await;
    pass_connected(2 * MINUTE).await;
    running.report_power(0, true).await;
    assert_eq!(running.send(open_netflix()).await, Ok(()));
    let record = running.adb.record();
    assert_eq!((record.connections, record.open), (1, 1));
    assert_eq!(running.tries().tries().len(), 1);
    running.stop().await;
}

/// Spec "Key removed on the TV": the key is marked and never offered, so no dialog appears; no
/// further attempt, and the TV stays usable. A key the TV allows leads out.
#[tokio::test]
async fn a_tv_that_does_not_know_the_key_gets_no_offer_and_is_marked() {
    let running = Running::with(knowing_no_key()).await;
    let mut remote = remote(&running.driver, &[TV]).await;
    running.tries().failed(ErrorKind::NotAuthorised).await;
    eventually("marked", || running.is_marked()).await;
    pass(30 * MINUTE).await;
    settle().await;
    // Not with the next remote connection either.
    running.net.session(0).end();
    pass(Duration::from_secs(1)).await;
    running
        .net
        .wait_for(|record| record.attempts.len() == 2)
        .await;
    settle().await;
    assert_eq!(running.tries().tries().len(), 1);
    let record = running.adb.record();
    assert_eq!((record.connections, record.signatures_rejected), (1, 1));
    assert_eq!(record.public_keys, Vec::<String>::new(), "no offer");
    assert_eq!(record.dialogs, 0);
    // The mark is ADB's alone.
    assert!(!running.stored().needs_pairing());
    assert_eq!(push(&mut remote, TV).await, 200);

    // Set up again, with another key.
    running.adb.allow_key(&other_key().public_form);
    running
        .set_adb(Some(Adb::new(other_key().pem.clone(), PORT)))
        .await;
    running.tries().connected(1).await;
    assert!(!running.is_marked());
    assert_eq!(running.adb.record().dialogs, 0);
    running.stop().await;
}

/// The same key after its setup: the mark is gone, and ADB is opened.
#[tokio::test]
async fn a_key_the_tv_allows_again_is_used_once_the_mark_is_gone() {
    let running = Running::with(knowing_no_key()).await;
    let _remote = remote(&running.driver, &[TV]).await;
    eventually("marked", || running.is_marked()).await;
    running.adb.allow_key(&key().public_form);
    settle().await;
    assert_eq!(running.tries().tries().len(), 1);
    running
        .set_adb(Some(Adb::new(key().pem.clone(), PORT)))
        .await;
    running.tries().connected(1).await;
    running.stop().await;
}

/// Spec "Wireless debugging only": no mark, no further attempt until the next remote connection.
#[tokio::test]
async fn a_tv_that_asks_for_tls_is_tried_once_per_remote_connection() {
    let running = Running::with(asking_for_tls()).await;
    let mut remote = remote(&running.driver, &[TV]).await;
    running.tries().failed(ErrorKind::TlsRequired).await;
    pass(30 * MINUTE).await;
    settle().await;
    assert_eq!(running.tries().tries().len(), 1);
    assert!(!running.is_marked());
    assert_eq!(push(&mut remote, TV).await, 200);

    running.net.session(0).end();
    let tried = |tries: &Vec<_>| tries.len() == 2;
    running.tries().wait_within(5 * SECOND, tried).await;
    assert_eq!(running.adb.record().public_keys, Vec::<String>::new());
    running.stop().await;
}

const SECOND: Duration = Duration::from_secs(1);

/// An attempt without an answer is given up after 10 s; nothing waits for it: a key goes out while
/// it runs.
#[tokio::test]
async fn an_attempt_without_an_answer_holds_nothing_up() {
    let running = Running::unreachable(allowing()).await;
    running.tries().answer(AdbAnswer::Hang);
    let mut remote = remote(&running.driver, &[TV]).await;
    let tried = |tries: &Vec<_>| tries.len() == 1;
    running.tries().wait_within(5 * SECOND, tried).await;
    assert_eq!(push(&mut remote, TV).await, 200);
    running.answer();
    pass(Duration::from_secs(9)).await;
    settle().await;
    assert_eq!(running.tries().tries().len(), 1);
    pass(Duration::from_secs(1)).await;
    let tries = running.tries().connected(1).await;
    assert_eq!((tries.len(), tries[0].result), (2, None), "one was dropped");
    running.stop().await;
}

// --- 3.4: the commands ----------------------------------------------------------------------------

const STARTING: &str = "Starting: Intent { act=android.intent.action.MAIN }\n";
const FAILED: &str = "Error: Activity class {com.netflix.ninja/x} does not exist.\n";
const INPUT: &str = "com.example.tvinput/.hdmi.HdmiInputService/HW3";

/// The text of the command that opens Netflix.
fn netflix() -> String {
    let activity = "com.netflix.ninja.MainActivity";
    app_command("com.netflix.ninja", activity, Category::LeanbackLauncher).expect("a command")
}

fn show_input(fallback: Option<&str>) -> Command {
    Command::Adb(AdbCommand::ShowInput {
        id: INPUT.to_owned(),
        port: None,
        fallback: fallback.map(|key| key.parse().expect("a key")),
    })
}

/// The selection of the input at the HDMI port `port`, or of one without a port.
fn select_input(port: Option<u8>) -> Command {
    Command::Adb(AdbCommand::ShowInput {
        id: INPUT.to_owned(),
        port,
        fallback: None,
    })
}

/// The text of the command that shows the input by `method`.
fn by(method: InputMethod) -> String {
    input_command(INPUT, method).expect("a command")
}

const PHILIPS: (&str, &str) = ("TPV", "2021/22 Philips UHD Android TV");
const SONY: (&str, &str) = ("Sony", "BRAVIA 4K VH2");
const NO_ACTIVITY: &str = "Error: Activity class {org.droidtv.playtv/x} does not exist.\n";

/// The commands of an input the TV was asked for, in their order.
fn asked_for_inputs(running: &Running) -> Vec<String> {
    let record = running.adb.record();
    let commands = record.streams.iter().map(|stream| stream.command.clone());
    commands
        .filter(|command| command.starts_with("am ") || command.starts_with("input "))
        .collect()
}

/// A TV whose remote connection reports this manufacturer and model, connected. Every way to show the
/// input works on it.
async fn tv_of((manufacturer, model): (&str, &str)) -> (Running, TestRemote) {
    let running = Running::with(allowing()).await;
    running.net.report_product(manufacturer, model);
    let key = |port| InputMethod::Key(InputKey::hdmi(port).expect("a key"));
    let app = InputMethod::TvApp;
    for method in [
        InputMethod::Passthrough,
        app(TvApp::Philips),
        app(TvApp::Sony),
        key(1),
        key(2),
    ] {
        running
            .adb
            .set_command(&by(method), Script::output(STARTING));
    }
    let remote = running.connected().await;
    (running, remote)
}

/// Spec "A Philips TV": its TV app is asked first, and the address alone if that is not there.
#[tokio::test]
async fn a_philips_tv_is_asked_by_its_tv_app_then_by_the_address() {
    let (running, _remote) = tv_of(PHILIPS).await;
    let app = by(InputMethod::TvApp(TvApp::Philips));
    let address = by(InputMethod::Passthrough);
    assert_eq!(running.send(select_input(Some(2))).await, Ok(()));
    let asked = asked_for_inputs(&running);
    assert_eq!(asked, std::slice::from_ref(&app), "it did it");

    let missing = Script::answer(STARTING, NO_ACTIVITY, 1);
    running.adb.set_command(&app, missing.clone());
    assert_eq!(running.send(select_input(None)).await, Ok(()));
    let asked = asked_for_inputs(&running);
    assert_eq!(asked[1..], [app.clone(), address.clone()]);

    // Neither: "not found", and nothing else is tried.
    running.adb.set_command(&address, missing);
    let result = running.send(select_input(Some(2))).await;
    assert_eq!(result, Err(CommandError::AdbNotStarted));
    let asked = asked_for_inputs(&running);
    assert_eq!(asked[3..], [app, address]);
    assert_eq!(running.net.record().lines(), [] as [&str; 0], "no fallback");
    running.stop().await;
}

/// Specs "A Sony TV", "A Sony TV without its TV app": the key of the HDMI port only if the TV app is not
/// there, and the address for an input without a key.
#[tokio::test]
async fn a_sony_tv_is_asked_by_its_tv_app_then_by_the_key_of_the_port() {
    let (running, _remote) = tv_of(SONY).await;
    let app = by(InputMethod::TvApp(TvApp::Sony));
    assert_eq!(running.send(select_input(Some(2))).await, Ok(()));
    assert_eq!(running.send(select_input(None)).await, Ok(()));
    assert_eq!(asked_for_inputs(&running), [app.as_str(), &app]);

    let missing = Script::answer(STARTING, NO_ACTIVITY, 1);
    running.adb.set_command(&app, missing);
    assert_eq!(running.send(select_input(Some(2))).await, Ok(()));
    assert_eq!(running.send(select_input(None)).await, Ok(()));
    let key = "input keyevent KEYCODE_TV_INPUT_HDMI_2";
    let address = by(InputMethod::Passthrough);
    let asked = asked_for_inputs(&running);
    assert_eq!(asked[2..], [app.as_str(), key, &app, &address]);
    assert_eq!(running.net.record().lines(), [] as [&str; 0], "no fallback");
    running.stop().await;
}

/// Every other TV gets the one command it got before.
#[tokio::test]
async fn another_tv_is_asked_by_the_address_alone() {
    for product in [("Hisense", "Smart TV"), ("Acme", "Scripted"), ("", "")] {
        let (running, _remote) = tv_of(product).await;
        assert_eq!(running.send(select_input(Some(2))).await, Ok(()));
        let address = by(InputMethod::Passthrough);
        let asked = asked_for_inputs(&running);
        assert_eq!(asked, std::slice::from_ref(&address), "{product:?}");
        let missing = Script::answer("", NO_ACTIVITY, 1);
        running.adb.set_command(&address, missing);
        let result = running.send(select_input(Some(2))).await;
        assert_eq!(result, Err(CommandError::AdbNotStarted));
        assert_eq!(asked_for_inputs(&running).len(), 2, "{product:?}");
        running.stop().await;
    }
}

/// The manufacturer and the model are the stored ones, also when the remote connection reports others;
/// without a stored or reported model, the one the ADB connection tells.
#[tokio::test]
async fn the_kind_of_the_tv_is_the_stored_one_or_what_adb_tells() {
    let app = by(InputMethod::TvApp(TvApp::Philips));
    let mut stored = adb_tv(TV, A);
    stored.set_manufacturer("TPV".to_owned());
    stored.set_model("QM16XE".to_owned());
    let running = Running::with_tvs(allowing(), vec![stored]).await;
    running.adb.set_command(&app, Script::output(STARTING));
    let _remote = running.connected().await;
    assert_eq!(running.send(select_input(Some(2))).await, Ok(()));
    assert_eq!(asked_for_inputs(&running), [app]);
    running.stop().await;

    let app = by(InputMethod::TvApp(TvApp::Sony));
    let mut config = allowing();
    config.description.model = Some(SONY.1.to_owned());
    let running = Running::with(config).await;
    running.net.report_product("", "");
    running.adb.set_command(&app, Script::output(STARTING));
    let _remote = running.connected().await;
    assert_eq!(running.send(select_input(Some(1))).await, Ok(()));
    assert_eq!(asked_for_inputs(&running), [app]);
    running.stop().await;
}

/// Spec "No answer" with two ways: 5 s for both together, and nothing after a way without an answer.
#[tokio::test]
async fn two_ways_to_show_an_input_have_one_limit() {
    let app = by(InputMethod::TvApp(TvApp::Philips));
    let address = by(InputMethod::Passthrough);
    // The first way is refused after 3 s and the second has no answer; the first has no answer.
    for refused in [true, false] {
        let (running, _remote) = tv_of(PHILIPS).await;
        let first = if refused {
            Script::Answer {
                stdout: Vec::new(),
                stderr: NO_ACTIVITY.into(),
                exit_code: 1,
                delay: 3 * SECOND,
            }
        } else {
            Script::Endless
        };
        running.adb.set_command(&app, first);
        running.adb.set_command(&address, Script::Endless);
        let commands = running.hooks.commands(TV);
        let sent = tokio::spawn(async move { commands.send(select_input(Some(2))).await });
        eventually("the first way", || asked_for_inputs(&running).len() == 1).await;
        let start = Instant::now();
        pass(3 * SECOND).await;
        if refused {
            eventually("the second way", || asked_for_inputs(&running).len() == 2).await;
        }
        pass(SECOND).await;
        settle().await;
        assert!(!sent.is_finished(), "before the limit");
        pass(SECOND).await;
        let result = sent.await.expect("runs");
        assert_eq!(result, Err(CommandError::Adb(ErrorKind::NoAnswer)));
        assert!(start.elapsed() < ADB_COMMAND_LIMIT + SECOND, "{refused}");
        let asked = asked_for_inputs(&running);
        assert_eq!(asked.len(), if refused { 2 } else { 1 });
        assert_eq!(running.net.record().lines(), [] as [&str; 0], "no fallback");
        running.stop().await;
    }
}

/// Specs "An app is started through ADB", "An input is shown through ADB": once over ADB, and
/// nothing else.
#[tokio::test]
async fn an_app_and_an_input_are_started_over_adb() {
    let running = Running::with(allowing()).await;
    let input = input_command(INPUT, InputMethod::Passthrough).expect("a command");
    for command in [&netflix(), &input] {
        running.adb.set_command(command, Script::output(STARTING));
    }
    let _remote = running.connected().await;
    assert_eq!(running.send(open_netflix()).await, Ok(()));
    assert_eq!(
        running.send(show_input(Some("TV_INPUT_HDMI_1"))).await,
        Ok(())
    );
    let record = running.adb.record();
    // The keeper of the lists asks the TV as well; it starts nothing.
    let sent = record.streams.iter().map(|s| s.command.as_str());
    let sent: Vec<&str> = sent.filter(|command| command.starts_with("am ")).collect();
    assert_eq!(sent, [netflix(), input]);
    assert_eq!(running.net.record().lines(), [] as [&str; 0], "no fallback");
    running.stop().await;
}

/// Spec "Removed on the TV": "not found", and no link after it.
#[tokio::test]
async fn an_app_that_is_not_started_is_not_found() {
    let running = Running::with(allowing()).await;
    running
        .adb
        .set_command(&netflix(), Script::answer("", FAILED, 1));
    let _remote = running.connected().await;
    let result = running.send(open_netflix()).await;
    assert_eq!(result, Err(CommandError::AdbNotStarted));
    assert_eq!(running.net.record().lines(), [] as [&str; 0], "no fallback");
    running.stop().await;
}

/// Spec "No answer": "timeout" after 5 s, below the 10 s of the SDK, and no link after it. The
/// connection stays.
#[tokio::test]
async fn a_command_without_an_answer_times_out_after_five_seconds() {
    let running = Running::with(allowing()).await;
    running.adb.set_command(&netflix(), Script::Endless);
    let _remote = running.connected().await;
    let commands = running.hooks.commands(TV);
    let sent = tokio::spawn(async move { commands.send(open_netflix()).await });
    let runs = |record: &fake_tv::adb::AdbRecord| record.stream_of(&netflix()).is_some();
    running.adb.wait_for(runs).await;
    let start = Instant::now();
    pass(ADB_COMMAND_LIMIT - SECOND).await;
    settle().await;
    assert!(!sent.is_finished(), "before the limit");
    pass(SECOND).await;
    let result = sent.await.expect("runs");
    assert_eq!(result, Err(CommandError::Adb(ErrorKind::NoAnswer)));
    assert_eq!(ADB_COMMAND_LIMIT, Duration::from_secs(5));
    assert!(start.elapsed() < ADB_COMMAND_LIMIT + SECOND);
    assert_eq!(running.net.record().lines(), [] as [&str; 0], "no fallback");
    // The command is given up on the TV, too, and the connection is used further.
    let given_up = |record: &fake_tv::adb::AdbRecord| {
        let stream = record.stream_of(&netflix());
        stream.is_some_and(|stream| stream.closed_by == Some(ClosedBy::Client))
    };
    running.adb.wait_for(given_up).await;
    running
        .adb
        .set_command(&netflix(), Script::output(STARTING));
    assert_eq!(running.send(open_netflix()).await, Ok(()));
    assert_eq!(running.adb.record().connections, 1);
    running.stop().await;
}

/// Spec "A key behind a selection": the commands of a TV run one after another, so a key waits for
/// the answer to a selection, and no longer than its limit.
#[tokio::test]
async fn a_key_behind_a_selection_without_an_answer_is_sent_after_five_seconds() {
    let running = Running::with(allowing()).await;
    running.adb.set_command(&netflix(), Script::Endless);
    let _remote = running.connected().await;
    let commands = running.hooks.commands(TV);
    let selected = tokio::spawn(async move { commands.send(open_netflix()).await });
    let runs = |record: &fake_tv::adb::AdbRecord| record.stream_of(&netflix()).is_some();
    running.adb.wait_for(runs).await;
    let commands = running.hooks.commands(TV);
    let key = Command::Key {
        key: "HOME".parse().expect("a key"),
        direction: Direction::Short,
    };
    let pressed = tokio::spawn(async move { commands.send(key).await });
    pass(ADB_COMMAND_LIMIT - SECOND).await;
    settle().await;
    assert!(!pressed.is_finished(), "it waits for the selection");
    pass(SECOND).await;
    let result = selected.await.expect("runs");
    assert_eq!(result, Err(CommandError::Adb(ErrorKind::NoAnswer)));
    assert_eq!(pressed.await.expect("runs"), Ok(()));
    assert_eq!(running.net.record().lines().len(), 1, "the key");
    running.stop().await;
}

/// The connection ends after the command was sent: "service unavailable", and no link after it,
/// since the TV may have done it.
#[tokio::test]
async fn a_connection_lost_after_a_command_uses_no_fallback() {
    let running = Running::with(allowing()).await;
    running.adb.set_command(&netflix(), Script::Endless);
    let _remote = running.connected().await;
    let commands = running.hooks.commands(TV);
    let sent = tokio::spawn(async move { commands.send(open_netflix()).await });
    let runs = |record: &fake_tv::adb::AdbRecord| record.stream_of(&netflix()).is_some();
    running.adb.wait_for(runs).await;
    running.adb.close_connections();
    let error = sent.await.expect("runs").expect_err("lost");
    let answer = entity::CommandError::from(error);
    assert!(
        matches!(answer, entity::CommandError::ServiceUnavailable(_)),
        "{answer:?}"
    );
    settle().await;
    assert_eq!(running.net.record().lines(), [] as [&str; 0], "no fallback");
    running.stop().await;
}

/// Specs "ADB not connected", "An input without a key": the link and the key go over the remote
/// connection; an input without a key is "service unavailable".
#[tokio::test]
async fn without_adb_the_fallback_is_used() {
    let running = Running::unreachable(allowing()).await;
    let _remote = remote(&running.driver, &[TV]).await;
    running.tries().failed(ErrorKind::ConnectionFailed).await;
    assert_eq!(running.send(open_netflix()).await, Ok(()));
    assert_eq!(
        running.send(show_input(Some("TV_INPUT_HDMI_1"))).await,
        Ok(())
    );
    let result = running.send(show_input(None)).await;
    assert_eq!(result, Err(CommandError::AdbNotConnected));
    let lines = running.net.record().lines();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0], "app netflix://");
    assert!(lines[1].starts_with("key "), "{lines:?}");
    running.stop().await;
}

// --- 3.5: the removal -----------------------------------------------------------------------------

/// The path of the driver's file on the TV.
fn put_helper(running: &Running) {
    running.adb.put_file(install::path(), install::DEX, 0o444);
    assert!(running.adb.has_helper_file());
}

const LIST: &str = r#"{"version":1,"read":"2026-12-19T10:00:00Z","apps":[{"package":"com.netflix.ninja","name":"Netflix"}]}"#;

/// Spec "TV on" of "Turning ADB off removes what belongs to it": the connection is closed, the
/// driver's file on the TV and what is kept are deleted, the key goes with the record; the TV stays
/// with its remote connection.
#[tokio::test]
async fn turning_adb_off_deletes_the_file_on_the_tv_and_what_is_kept() {
    let tvs = vec![adb_tv(TV, A), adb_tv(OTHER, A)];
    let running = Running::with_tvs(allowing(), tvs).await;
    keep(&running.data, TV, LIST);
    keep(&running.data, OTHER, LIST);
    let mut remote = running.connected().await;
    put_helper(&running);
    running.set_adb(None).await;
    eventually("the file on the TV", || !running.adb.has_helper_file()).await;
    let dir = kept(&running.data, TV);
    let dir = dir.parent().expect("a directory");
    eventually("what is kept", || !dir.exists()).await;
    assert!(kept(&running.data, OTHER).exists(), "of this TV only");
    let record = running.adb.wait_for(|record| record.open == 0).await;
    assert_eq!(record.connections, 2, "one for the removal");
    assert_eq!((record.public_keys.len(), record.dialogs), (0, 0));
    assert_eq!(push(&mut remote, TV).await, 200);
    pass(MINUTE).await;
    settle().await;
    assert_eq!(running.tries().tries().len(), 2, "ADB is off");
    running.stop().await;
}

/// A removed TV: the same; other files of the TV stay.
#[tokio::test]
async fn a_removed_tv_has_its_adb_removed() {
    let running = Running::with(allowing()).await;
    keep(&running.data, TV, LIST);
    put_helper(&running);
    running.adb.put_file("/data/local/tmp/other", "x", 0o644);
    running.store.devices().remove(TV).await.expect("removed");
    eventually("the file on the TV", || !running.adb.has_helper_file()).await;
    eventually("what is kept", || !kept(&running.data, TV).exists()).await;
    assert!(running.adb.file("/data/local/tmp/other").is_some());
    running.stop().await;
}

/// Spec "TV off" of "Turning ADB off removes what belongs to it": the TV is removed at once, and
/// what is kept goes within 5 s.
#[tokio::test]
async fn a_tv_that_does_not_answer_holds_no_removal_up() {
    let running = Running::unreachable(allowing()).await;
    running.tries().answer(AdbAnswer::Hang);
    keep(&running.data, TV, LIST);
    running.store.devices().remove(TV).await.expect("removed");
    let removed = || running.hooks.removed.lock().expect("a list").clone();
    eventually("the TV is removed", || removed() == [TV]).await;
    let tried = |tries: &Vec<_>| tries.len() == 1;
    running.tries().wait_within(5 * SECOND, tried).await;
    assert!(kept(&running.data, TV).exists(), "the TV is asked first");
    pass(ADB_REMOVAL_LIMIT).await;
    eventually("what is kept", || !kept(&running.data, TV).exists()).await;
    assert_eq!(running.tries().tries().len(), 1, "asked once");
    running.stop().await;
}

/// A device that takes the connection and answers nothing, and one that refuses the key.
#[tokio::test]
async fn what_is_kept_is_deleted_whatever_the_tv_answers() {
    let running = Running::unreachable(knowing_no_key()).await;
    keep(&running.data, TV, LIST);
    running.answer();
    running.set_adb(None).await;
    eventually("what is kept", || !kept(&running.data, TV).exists()).await;
    let record = running.adb.record();
    assert_eq!(
        (record.signatures_rejected, record.public_keys.len()),
        (1, 0)
    );
    running.stop().await;

    let running = Running::unreachable(allowing()).await;
    keep(&running.data, TV, LIST);
    running.adb.set_silent(true);
    running.answer();
    running.set_adb(None).await;
    running.adb.wait_for(|record| record.open == 1).await;
    pass(ADB_REMOVAL_LIMIT).await;
    eventually("what is kept", || !kept(&running.data, TV).exists()).await;
    running.adb.wait_for(|record| record.open == 0).await;
    running.stop().await;
}

/// ADB is set up again before the removal had its turn: the list belongs to the new member.
#[tokio::test]
async fn a_tv_that_has_adb_again_keeps_its_list() {
    let running = Running::unreachable(allowing()).await;
    running.tries().answer(AdbAnswer::Hang);
    keep(&running.data, TV, LIST);
    running.set_adb(None).await;
    let tried = |tries: &Vec<_>| tries.len() == 1;
    running.tries().wait_within(5 * SECOND, tried).await;
    running
        .set_adb(Some(Adb::new(other_key().pem.clone(), PORT)))
        .await;
    pass(ADB_REMOVAL_LIMIT).await;
    settle().await;
    assert!(kept(&running.data, TV).exists());
    running.stop().await;
}

/// Design D12: four removals at a time, together with those of the SHIELDs.
#[tokio::test]
async fn the_removals_of_adb_and_the_shield_share_their_queue() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    shield.set_silent(true);
    let net = ScriptedNetwork::default();
    net.shield_at(shield.port());
    net.scripted_adb().answer(AdbAnswer::Hang);
    // One removal of the SHIELD and five of ADB, in this order.
    let ids: Vec<String> = (1..=6).map(|n| format!("0A1B2C3D4E{n:02}")).collect();
    let mut tvs: Vec<_> = ids.iter().map(|id| adb_tv(id, A)).collect();
    tvs[0].set_adb(None);
    tvs[0].set_shield(Some(shield_pairing(&shield, "0123456789abcdef")));
    let config = AdbConfig::default();
    let driver = Driver::start().await;
    let running = Running::start(driver, TestDir::new(), net, config, false, tvs).await;
    for id in &ids {
        running.store.devices().remove(id).await.expect("removed");
    }
    shield.wait_for(|record| record.connections == 1).await;
    let others = REMOVAL_JOBS - 1;
    let tried = |count: usize| move |tries: &Vec<_>| tries.len() == count;
    running.tries().wait_within(5 * SECOND, tried(others)).await;
    settle().await;
    assert_eq!(running.tries().tries().len(), others, "the others wait");
    pass(ADB_REMOVAL_LIMIT.max(UNPAIR_LIMIT)).await;
    running.tries().wait_within(5 * SECOND, tried(5)).await;
    running.stop().await;
}

/// Design D12: at the start, what is kept of TVs without ADB is deleted, and nothing else.
#[tokio::test]
async fn at_the_start_what_is_kept_of_tvs_without_adb_is_deleted() {
    const GONE: &str = "0A1B2C3D4E03";
    let data = TestDir::new();
    for id in [TV, OTHER, GONE] {
        keep(&data, id, LIST);
    }
    data.write("other", "x");
    let shield = keeper::dir_of(data.path(), TV).expect("a plain name");
    let tvs = vec![adb_tv(TV, A), tv(OTHER, A)];
    let net = ScriptedNetwork::default();
    let driver = Driver::start().await;
    let running = Running::start(driver, data, net, allowing(), true, tvs).await;
    eventually("deleted", || {
        !kept(&running.data, OTHER).exists() && !kept(&running.data, GONE).exists()
    })
    .await;
    assert!(kept(&running.data, TV).exists());
    assert_eq!(running.data.files(), ["adb", "other"]);
    assert!(!shield.exists());
    assert_eq!(running.tries().tries().len(), 0, "no TV is asked");
    running.stop().await;
}

/// The kept images of ADB's apps go with it; the banners of a SHIELD paired for its apps, which are
/// kept under the same keys, stay.
#[tokio::test]
async fn the_images_of_adbs_apps_go_unless_they_are_the_shields() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let artwork = TestDir::new();
    let data = TestDir::new();
    let net = ScriptedNetwork::default();
    net.shield_at(shield.port());
    let mut both = adb_tv(OTHER, A);
    both.set_shield(Some(shield_pairing(&shield, "0123456789abcdef")));
    let driver = Driver::keeping(artwork.path()).await;
    let handle = driver.handle.clone();
    for id in [TV, OTHER] {
        keep(&data, id, LIST);
        for package in ["com.netflix.ninja", "org.example.other"] {
            let image = Image::from_bytes(Banner::default().body().expect("an image"));
            let source = ArtworkSource::from(image.expect("an image")).with_key(package);
            let scope = handle.artwork().scoped(id);
            scope.keep(source).await.expect("kept");
        }
    }
    let tvs = vec![adb_tv(TV, A), both];
    let running = Running::start(driver, data, net, allowing(), true, tvs).await;
    for id in [TV, OTHER] {
        let devices = running.store.devices();
        devices
            .update(id, |tv| tv.set_adb(None))
            .await
            .expect("stored");
        eventually("what is kept", || !kept(&running.data, id).exists()).await;
    }
    let mut left = Vec::new();
    for id in [TV, OTHER] {
        for package in ["com.netflix.ninja", "org.example.other"] {
            let scope = handle.artwork().scoped(id);
            left.push(scope.cached(package).await.is_some());
        }
    }
    assert_eq!(left, [false, true, true, true]);
    running.stop().await;
}

/// The same at the start, for a removal the driver did not finish: the images of a TV that is gone
/// go, the banners of a SHIELD paired for its apps stay.
#[tokio::test]
async fn at_the_start_the_banners_of_a_shield_stay() {
    const GONE: &str = "0A1B2C3D4E03";
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let artwork = TestDir::new();
    let data = TestDir::new();
    let net = ScriptedNetwork::default();
    net.shield_at(shield.port());
    let mut paired = tv(OTHER, A);
    paired.set_shield(Some(shield_pairing(&shield, "0123456789abcdef")));
    let driver = Driver::keeping(artwork.path()).await;
    let handle = driver.handle.clone();
    for id in [OTHER, GONE] {
        keep(&data, id, LIST);
        let image = Image::from_bytes(Banner::default().body().expect("an image"));
        let source = ArtworkSource::from(image.expect("an image")).with_key("com.netflix.ninja");
        let scope = handle.artwork().scoped(id);
        scope.keep(source).await.expect("kept");
    }
    let running = Running::start(driver, data, net, allowing(), true, vec![paired]).await;
    let mut cleared = false;
    for _ in 0..200 {
        let scope = handle.artwork().scoped(GONE);
        cleared = scope.cached("com.netflix.ninja").await.is_none();
        if cleared {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(cleared, "the images of the TV that is gone");
    settle().await;
    assert!(!kept(&running.data, OTHER).exists());
    let scope = handle.artwork().scoped(OTHER);
    assert!(scope.cached("com.netflix.ninja").await.is_some());
    running.stop().await;
}
